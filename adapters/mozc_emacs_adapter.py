#!/usr/bin/env python3
"""Persistent matcha adapter for Mozc's supported Emacs helper protocol."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, TextIO


def katakana_to_hiragana(text: str) -> str:
    return "".join(
        chr(ord(character) - 0x60)
        if "ァ" <= character <= "ヶ"
        else character
        for character in text
    )


def parse_sexpr(source: str) -> Any:
    tokens = _tokenize(source)
    position = 0

    def parse() -> Any:
        nonlocal position
        if position >= len(tokens):
            raise ValueError("unexpected end of S-expression")
        token = tokens[position]
        position += 1
        if token == "(":
            values = []
            while position < len(tokens) and tokens[position] != ")":
                values.append(parse())
            if position >= len(tokens):
                raise ValueError("unclosed S-expression")
            position += 1
            return values
        if token == ")":
            raise ValueError("unexpected closing parenthesis")
        if token.startswith('"'):
            return _decode_string(token)
        return token

    value = parse()
    if position != len(tokens):
        raise ValueError("trailing S-expression tokens")
    return value


def assoc(alist: list[Any], key: str) -> Any | None:
    for item in alist:
        if not isinstance(item, list) or not item or item[0] != key:
            continue
        if len(item) >= 3 and item[1] == ".":
            return item[2]
        return item[1:]
    return None


def extract_preedit(response_line: str) -> tuple[str, list[int]]:
    response = parse_sexpr(response_line)
    output = assoc(response, "output")
    preedit = assoc(output, "preedit") if isinstance(output, list) else None
    segments = assoc(preedit, "segment") if isinstance(preedit, list) else None
    if not isinstance(segments, list) or not segments:
        raise ValueError("Mozc response has no preedit segments")

    values: list[str] = []
    keys: list[str] = []
    for segment in segments:
        if not isinstance(segment, list):
            raise ValueError("invalid Mozc preedit segment")
        value = assoc(segment, "value")
        key = assoc(segment, "key")
        if not isinstance(value, str):
            raise ValueError("Mozc preedit segment has no value")
        values.append(value)
        keys.append(key if isinstance(key, str) else "")

    boundaries: list[int] = []
    if all(keys):
        consumed = 0
        for key in keys[:-1]:
            consumed += len(key)
            boundaries.append(consumed)
    return "".join(values), boundaries


class MozcHelper:
    def __init__(self, executable: Path, profile: Path):
        environment = os.environ.copy()
        environment["HOME"] = str(profile)
        environment["XDG_CONFIG_HOME"] = str(profile / ".config")
        (profile / ".config" / "mozc").mkdir(parents=True, exist_ok=True)
        self.process = subprocess.Popen(
            [str(executable), "--suppress_stderr"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",
            env=environment,
        )
        self.input: TextIO = self.process.stdin  # type: ignore[assignment]
        self.output: TextIO = self.process.stdout  # type: ignore[assignment]
        self.greeting = self._readline()
        version = re.search(r'\(version \. "([^"]+)"\)', self.greeting)
        if version is None:
            raise RuntimeError("Mozc helper did not report its version")
        self.version = version.group(1)
        self.event_id = 0

    def command(self, command: str) -> str:
        self.input.write(f"({self.event_id} {command})\n")
        self.input.flush()
        self.event_id += 1
        return self._readline()

    def create_session(self) -> int:
        response = self.command("CreateSession")
        match = re.search(r"\(emacs-session-id \. ([0-9]+)\)", response)
        if match is None:
            raise RuntimeError("Mozc helper did not create a session")
        return int(match.group(1))

    def convert(self, reading: str) -> tuple[str, list[int], int]:
        session_id = self.create_session()
        key_string = json.dumps(
            katakana_to_hiragana(reading), ensure_ascii=False
        )
        self.command(f"SendKey {session_id} 97 {key_string}")
        started = time.monotonic_ns()
        converted = self.command(f"SendKey {session_id} space")
        engine_duration_ns = time.monotonic_ns() - started
        result = extract_preedit(converted)
        self.command(f"DeleteSession {session_id}")
        return result[0], result[1], engine_duration_ns

    def close(self) -> None:
        if self.process.poll() is None:
            self.input.close()
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()

    def _readline(self) -> str:
        line = self.output.readline()
        if not line:
            raise RuntimeError("Mozc helper exited unexpectedly")
        return line.rstrip("\n")


def _tokenize(source: str) -> list[str]:
    tokens: list[str] = []
    position = 0
    while position < len(source):
        character = source[position]
        if character.isspace():
            position += 1
        elif character in "()":
            tokens.append(character)
            position += 1
        elif character == '"':
            end = position + 1
            escaped = False
            while end < len(source):
                current = source[end]
                if current == '"' and not escaped:
                    end += 1
                    break
                if current == "\\" and not escaped:
                    escaped = True
                else:
                    escaped = False
                end += 1
            else:
                raise ValueError("unclosed quoted string")
            tokens.append(source[position:end])
            position = end
        else:
            end = position
            while end < len(source) and not source[end].isspace() and source[end] not in "()":
                end += 1
            tokens.append(source[position:end])
            position = end
    return tokens


def _decode_string(token: str) -> str:
    result: list[str] = []
    index = 1
    escapes = {
        "a": "\a",
        "b": "\b",
        "t": "\t",
        "n": "\n",
        "v": "\v",
        "f": "\f",
        "r": "\r",
        "s": " ",
        "d": "\x7f",
    }
    while index < len(token) - 1:
        character = token[index]
        if character == "\\":
            index += 1
            if index >= len(token) - 1:
                raise ValueError("incomplete string escape")
            character = escapes.get(token[index], token[index])
        result.append(character)
        index += 1
    return "".join(result)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--helper", type=Path, required=True)
    parser.add_argument("--profile", type=Path)
    parser.add_argument("--build-id")
    arguments = parser.parse_args()

    temporary_profile = None
    profile = arguments.profile
    if profile is None:
        temporary_profile = tempfile.TemporaryDirectory(prefix="matcha-mozc-")
        profile = Path(temporary_profile.name)

    helper = MozcHelper(arguments.helper, profile)
    descriptor = {
        "engine_id": "mozc-emacs-helper",
        "build_id": arguments.build_id or f"mozc-{helper.version}",
        "capabilities": {
            "full_text_n_best": False,
            "segment_candidates": False,
            "boundaries": True,
            "left_context": False,
            "learning": False,
            "prediction": False,
            "scores": False,
        },
        "score_order": "unspecified",
        "score_stage": "final-ranking",
    }
    print(json.dumps(descriptor, ensure_ascii=False), flush=True)

    try:
        for line in sys.stdin:
            request = json.loads(line)
            try:
                value, boundaries, engine_duration_ns = helper.convert(request["reading"])
                candidate = {
                    "text": value,
                    "unit": "full-text",
                    "score": None,
                    "boundaries": boundaries,
                    "source": "mozc-preedit",
                }
                response = {
                    "case_id": request["case_id"],
                    "request_id": request["request_id"],
                    "status": "success",
                    "candidates": [candidate],
                    "truncated": True,
                    "error": None,
                    "duration_ns": None,
                    "engine_duration_ns": engine_duration_ns,
                }
            except Exception as error:  # one bad case must remain a measured sample
                response = {
                    "case_id": request.get("case_id", ""),
                    "request_id": request.get("request_id", ""),
                    "status": "error",
                    "candidates": [],
                    "truncated": True,
                    "error": str(error),
                    "duration_ns": None,
                    "engine_duration_ns": None,
                }
            print(json.dumps(response, ensure_ascii=False), flush=True)
    finally:
        helper.close()
        if temporary_profile is not None:
            temporary_profile.cleanup()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
