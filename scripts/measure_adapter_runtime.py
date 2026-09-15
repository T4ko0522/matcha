#!/usr/bin/env python3
"""Measure one persistent adapter's load, first response, and resident memory."""

from __future__ import annotations

import argparse
import json
import os
import select
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, TextIO


def _readline(stream: TextIO, deadline_seconds: float, label: str) -> str:
    ready, _, _ = select.select([stream], [], [], deadline_seconds)
    if not ready:
        raise TimeoutError(f"{label} timed out")
    line = stream.readline()
    if not line:
        raise RuntimeError(f"adapter exited before {label}")
    return line


def _memory_kb(pid: int) -> dict[str, int]:
    values: dict[str, int] = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        name, separator, rest = line.partition(":")
        if separator and name in {"VmRSS", "VmHWM"}:
            values[name] = int(rest.strip().split()[0])
    return values


def measure(
    command: list[str],
    request: dict[str, object],
    startup_deadline_seconds: float,
    request_deadline_seconds: float,
) -> dict[str, Any]:
    if not command:
        raise ValueError("adapter command is empty")
    started = time.monotonic_ns()
    process = subprocess.Popen(
        command,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
    )
    assert process.stdin is not None and process.stdout is not None
    try:
        descriptor = json.loads(
            _readline(process.stdout, startup_deadline_seconds, "descriptor")
        )
        startup_ns = time.monotonic_ns() - started
        memory_after_startup = _memory_kb(process.pid)

        request_started = time.monotonic_ns()
        process.stdin.write(json.dumps(request, ensure_ascii=False) + "\n")
        process.stdin.flush()
        response = json.loads(
            _readline(process.stdout, request_deadline_seconds, "first response")
        )
        first_request_ns = time.monotonic_ns() - request_started
        if response.get("status") != "success":
            raise RuntimeError(str(response.get("error") or "adapter request failed"))
        memory_after_response = _memory_kb(process.pid)
        peak_rss_kb = max(
            memory_after_startup.get("VmHWM", memory_after_startup.get("VmRSS", 0)),
            memory_after_response.get("VmHWM", memory_after_response.get("VmRSS", 0)),
        )
        return {
            "schema_version": 1,
            "measured_at": datetime.now(timezone.utc).isoformat(),
            "command": command,
            "startup_ns": startup_ns,
            "first_request_ns": first_request_ns,
            "engine_duration_ns": response.get("engine_duration_ns"),
            "memory_after_startup_kb": memory_after_startup,
            "memory_after_response_kb": memory_after_response,
            "peak_rss_kb": peak_rss_kb,
            "descriptor": descriptor,
            "response": response,
        }
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        for stream in (process.stdin, process.stdout, process.stderr):
            if stream is not None:
                stream.close()


def _write_json_atomic(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(
        prefix=path.name + ".", suffix=".partial", dir=path.parent
    )
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as output:
            json.dump(value, output, ensure_ascii=False, indent=2)
            output.write("\n")
        os.replace(temporary_name, path)
    finally:
        if os.path.exists(temporary_name):
            os.unlink(temporary_name)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--startup-deadline-seconds", type=float, default=120.0)
    parser.add_argument("--request-deadline-seconds", type=float, default=10.0)
    parser.add_argument("command", nargs=argparse.REMAINDER)
    arguments = parser.parse_args()
    command = arguments.command[1:] if arguments.command[:1] == ["--"] else arguments.command
    request = {
        "case_id": "runtime-probe",
        "request_id": "first-request",
        "mode": "classical",
        "reading": "にほんごにゅうりょく",
        "left_context": None,
        "candidate_limit": 5,
        "deadline_ms": int(arguments.request_deadline_seconds * 1000),
    }
    result = measure(
        command,
        request,
        arguments.startup_deadline_seconds,
        arguments.request_deadline_seconds,
    )
    _write_json_atomic(arguments.output, result)
    print(arguments.output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
