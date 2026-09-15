#!/usr/bin/env python3
"""Replay saved IME candidates through the Warabi v2 reranker."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import unicodedata
from pathlib import Path
from typing import Any, TextIO


MODEL_MAX_LENGTH = 224


def normalize_reading(reading: str) -> str:
    normalized = unicodedata.normalize("NFKC", reading).lower()
    return "".join(
        chr(ord(character) - 0x60)
        if ("ァ" <= character <= "ヶ" or character in "ヽヾ")
        else character
        for character in normalized
    )


def load_responses(path: Path) -> dict[str, dict[str, Any]]:
    responses: dict[str, dict[str, Any]] = {}
    with path.open(encoding="utf-8") as stream:
        for line_number, line in enumerate(stream, start=1):
            try:
                response = json.loads(line)
            except json.JSONDecodeError as error:
                raise ValueError(f"invalid response JSON at line {line_number}: {error}") from error
            if not isinstance(response, dict):
                raise ValueError(f"response at line {line_number} must be a JSON object")
            case_id = response.get("case_id")
            if not isinstance(case_id, str) or not case_id:
                raise ValueError(f"response at line {line_number} has no case_id")
            if case_id in responses:
                raise ValueError(f"duplicate response case_id: {case_id}")
            responses[case_id] = response
    return responses


class ScorerProcess:
    def __init__(self, executable: Path, model: Path):
        self.process = subprocess.Popen(
            [str(executable), str(model)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
        )

    def score(
        self, context: str, reading: str, candidates: list[str]
    ) -> tuple[list[float], int]:
        if self.process.poll() is not None:
            raise RuntimeError(self._exit_error())
        assert self.process.stdin is not None
        assert self.process.stdout is not None
        request = {"context": context, "reading": reading, "candidates": candidates}
        try:
            self.process.stdin.write(json.dumps(request, ensure_ascii=False) + "\n")
            self.process.stdin.flush()
        except BrokenPipeError as error:
            raise RuntimeError(self._exit_error()) from error
        line = self.process.stdout.readline()
        if not line:
            self.process.wait()
            raise RuntimeError(self._exit_error())
        try:
            response = json.loads(line)
            scores = response["scores"]
            duration = response["engine_duration_ns"]
        except (json.JSONDecodeError, KeyError, TypeError) as error:
            raise RuntimeError(f"invalid scorer response: {line.rstrip()}") from error
        if not isinstance(scores, list) or not all(
            isinstance(score, (int, float)) and not isinstance(score, bool)
            for score in scores
        ):
            raise RuntimeError("scorer scores must be a numeric JSON array")
        if not isinstance(duration, int) or isinstance(duration, bool) or duration < 0:
            raise RuntimeError("scorer engine_duration_ns must be a non-negative integer")
        return [float(score) for score in scores], duration

    def _exit_error(self) -> str:
        status = self.process.poll()
        detail = ""
        if self.process.stderr is not None and status is not None:
            detail = self.process.stderr.read().strip()
        message = f"scorer exited with status {status}"
        return f"{message}: {detail}" if detail else message

    def close(self) -> None:
        if self.process.stdin is not None:
            self.process.stdin.close()
        if self.process.poll() is None:
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.terminate()
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait()
        if self.process.stdout is not None:
            self.process.stdout.close()
        if self.process.stderr is not None:
            self.process.stderr.close()


def _descriptor(build_id: str, use_context: bool) -> dict[str, object]:
    return {
        "engine_id": "hazkey+warabi-v2-trace",
        "build_id": build_id,
        "capabilities": {
            "full_text_n_best": True,
            "segment_candidates": False,
            "boundaries": False,
            "left_context": use_context,
            "learning": False,
            "prediction": False,
            "scores": True,
        },
        "score_order": "higher-is-better",
        "score_stage": "final-ranking",
    }


def _error_response(request: object, error: Exception) -> dict[str, object]:
    request_object = request if isinstance(request, dict) else {}
    return {
        "case_id": request_object.get("case_id", ""),
        "request_id": request_object.get("request_id", ""),
        "status": "error",
        "candidates": [],
        "truncated": True,
        "error": str(error),
        "duration_ns": None,
        "engine_duration_ns": None,
    }


def _rerank(
    scorer: Any,
    trace: dict[str, Any],
    request: dict[str, Any],
    use_context: bool,
) -> dict[str, object]:
    case_id = request["case_id"]
    if trace.get("status") != "success":
        raise ValueError(f"saved response for {case_id} is not successful")
    raw_candidates = trace.get("candidates")
    if not isinstance(raw_candidates, list) or not raw_candidates:
        raise ValueError(f"saved response for {case_id} has no candidates")

    texts: list[str] = []
    for index, candidate in enumerate(raw_candidates):
        if not isinstance(candidate, dict):
            raise ValueError(f"candidate {index} for {case_id} is not an object")
        text = candidate.get("text")
        if not isinstance(text, str) or not text:
            raise ValueError(f"candidate {index} for {case_id} has no text")
        texts.append(text)

    limit = int(request["candidate_limit"])
    if limit <= 0:
        raise ValueError("candidate_limit must be positive")
    normalized_reading = normalize_reading(str(request["reading"]))
    reading_length = sum(not character.isspace() for character in normalized_reading)
    if any(
        4 + reading_length + sum(not character.isspace() for character in text)
        > MODEL_MAX_LENGTH
        for text in texts
    ):
        return {
            "case_id": case_id,
            "request_id": request["request_id"],
            "status": "success",
            "candidates": raw_candidates[:limit],
            "truncated": bool(trace.get("truncated")) or len(raw_candidates) > limit,
            "error": None,
            "duration_ns": None,
            "engine_duration_ns": 0,
        }

    context = str(request.get("left_context") or "") if use_context else ""
    scores, engine_duration_ns = scorer.score(
        context, normalized_reading, texts
    )
    if len(scores) != len(raw_candidates):
        raise ValueError(
            f"reranker returned {len(scores)} scores for {len(raw_candidates)} candidates"
        )

    ranked: list[dict[str, Any]] = []
    for candidate, score in sorted(
        zip(raw_candidates, scores, strict=True), key=lambda item: item[1], reverse=True
    ):
        reranked = dict(candidate)
        reranked["score"] = score
        source = reranked.get("source")
        reranked["source"] = f"{source}+warabi-v2" if source else "warabi-v2"
        ranked.append(reranked)

    return {
        "case_id": case_id,
        "request_id": request["request_id"],
        "status": "success",
        "candidates": ranked[:limit],
        "truncated": bool(trace.get("truncated")) or len(ranked) > limit,
        "error": None,
        "duration_ns": None,
        "engine_duration_ns": engine_duration_ns,
    }


def run_adapter(
    scorer: Any,
    responses: dict[str, dict[str, Any]],
    build_id: str,
    use_context: bool,
    input_stream: TextIO,
    output_stream: TextIO,
) -> int:
    print(
        json.dumps(_descriptor(build_id, use_context), ensure_ascii=False),
        file=output_stream,
        flush=True,
    )
    try:
        for line in input_stream:
            request: object = {}
            try:
                request = json.loads(line)
                if not isinstance(request, dict):
                    raise ValueError("request must be a JSON object")
                case_id = request["case_id"]
                if case_id not in responses:
                    raise KeyError(f"no saved response for case_id {case_id}")
                result = _rerank(scorer, responses[case_id], request, use_context)
            except Exception as error:
                result = _error_response(request, error)
            print(json.dumps(result, ensure_ascii=False), file=output_stream, flush=True)
    finally:
        scorer.close()
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--scorer", type=Path, required=True)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--responses", type=Path, required=True)
    parser.add_argument("--build-id", required=True)
    parser.add_argument("--use-context", action="store_true")
    arguments = parser.parse_args()
    return run_adapter(
        ScorerProcess(arguments.scorer, arguments.model),
        load_responses(arguments.responses),
        arguments.build_id,
        arguments.use_context,
        sys.stdin,
        sys.stdout,
    )


if __name__ == "__main__":
    raise SystemExit(main())
