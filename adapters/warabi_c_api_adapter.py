#!/usr/bin/env python3
"""Persistent matcha adapter for Warabi Engine's C API."""

from __future__ import annotations

import argparse
import ctypes
import json
import os
import sys
import time
import unicodedata
from pathlib import Path
from typing import Any, TextIO


def normalize_reading(reading: str) -> str:
    normalized = unicodedata.normalize("NFKC", reading).lower()
    return "".join(
        chr(ord(character) - 0x60)
        if ("ァ" <= character <= "ヶ" or character in "ヽヾ")
        else character
        for character in normalized
    )


def load_library(path: Path) -> Any:
    library = ctypes.CDLL(str(path))
    library.ime_engine_new.argtypes = [
        ctypes.c_char_p,
        ctypes.c_char_p,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    library.ime_engine_new.restype = ctypes.c_void_p
    library.ime_engine_convert.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_char_p,
        ctypes.c_uint32,
    ]
    library.ime_engine_convert.restype = ctypes.c_void_p
    library.ime_string_free.argtypes = [ctypes.c_void_p]
    library.ime_string_free.restype = None
    library.ime_engine_free.argtypes = [ctypes.c_void_p]
    library.ime_engine_free.restype = None
    return library


def _decode_owned_string(library: Any, pointer: int) -> str:
    try:
        return ctypes.string_at(pointer).decode("utf-8")
    finally:
        library.ime_string_free(pointer)


class WarabiEngine:
    def __init__(self, library: Any, dictionary: Path, model: Path | None):
        self.library = library
        self.reranker = model is not None
        self.handle: int | None = None
        error = ctypes.c_void_p()
        handle = library.ime_engine_new(
            os.fsencode(dictionary),
            os.fsencode(model) if model is not None else None,
            ctypes.byref(error),
        )
        if not handle:
            detail = (
                _decode_owned_string(library, error.value)
                if error.value is not None
                else "Warabi engine initialization failed"
            )
            raise RuntimeError(detail)
        self.handle = handle

    def convert(
        self, reading: str, context: str, candidate_limit: int
    ) -> tuple[list[dict[str, object]], bool, int]:
        started = time.monotonic_ns()
        result = self.library.ime_engine_convert(
            self.handle,
            normalize_reading(reading).encode("utf-8"),
            context.encode("utf-8"),
            candidate_limit,
        )
        engine_duration_ns = time.monotonic_ns() - started
        if not result:
            raise RuntimeError("Warabi conversion returned a null string")
        payload = _decode_owned_string(self.library, result)
        raw_candidates = json.loads(payload)
        if not isinstance(raw_candidates, list):
            raise ValueError("Warabi candidate response must be a JSON array")

        candidates = [self._candidate(candidate) for candidate in raw_candidates]
        return candidates, len(raw_candidates) >= candidate_limit, engine_duration_ns

    def _candidate(self, candidate: object) -> dict[str, object]:
        if not isinstance(candidate, dict):
            raise ValueError("Warabi candidate must be a JSON object")
        kind = str(candidate["kind"])
        source = f"warabi:{kind}"
        if candidate.get("whole_exact") is True:
            source += ":whole-exact"
        score = (
            candidate.get("blended_score")
            if self.reranker
            else candidate["search_cost"]
        )
        return {
            "text": candidate["text"],
            "unit": "full-text",
            "score": score,
            "boundaries": None,
            "source": source,
        }

    def close(self) -> None:
        if self.handle is not None:
            self.library.ime_engine_free(self.handle)
            self.handle = None


def _descriptor(model: Path | None, build_id: str) -> dict[str, object]:
    return {
        "engine_id": "warabi-engine",
        "build_id": build_id,
        "capabilities": {
            "full_text_n_best": True,
            "segment_candidates": False,
            "boundaries": False,
            "left_context": True,
            "learning": False,
            "prediction": False,
            "scores": True,
        },
        "score_order": "higher-is-better" if model is not None else "lower-is-better",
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


def run_adapter(
    library: Any,
    dictionary: Path,
    model: Path | None,
    build_id: str,
    input_stream: TextIO,
    output_stream: TextIO,
) -> int:
    engine = WarabiEngine(library, dictionary, model)
    print(
        json.dumps(_descriptor(model, build_id), ensure_ascii=False),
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
                candidates, truncated, engine_duration_ns = engine.convert(
                    str(request["reading"]),
                    str(request.get("left_context") or ""),
                    int(request["candidate_limit"]),
                )
                response = {
                    "case_id": request["case_id"],
                    "request_id": request["request_id"],
                    "status": "success",
                    "candidates": candidates,
                    "truncated": truncated,
                    "error": None,
                    "duration_ns": None,
                    "engine_duration_ns": engine_duration_ns,
                }
            except Exception as error:
                response = _error_response(request, error)
            print(json.dumps(response, ensure_ascii=False), file=output_stream, flush=True)
    finally:
        engine.close()
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--library", type=Path, required=True)
    parser.add_argument("--dictionary", type=Path, required=True)
    parser.add_argument("--model", type=Path)
    parser.add_argument("--build-id", required=True)
    arguments = parser.parse_args()
    return run_adapter(
        load_library(arguments.library),
        arguments.dictionary,
        arguments.model,
        arguments.build_id,
        sys.stdin,
        sys.stdout,
    )


if __name__ == "__main__":
    raise SystemExit(main())
