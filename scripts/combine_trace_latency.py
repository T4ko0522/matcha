#!/usr/bin/env python3
"""Combine saved candidate-generation and trace-reranker latency fields."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import tempfile
from pathlib import Path


def _digest(path: Path) -> str:
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            value.update(block)
    return value.hexdigest()


def _load(path: Path) -> dict[str, dict[str, object]]:
    result: dict[str, dict[str, object]] = {}
    for line_number, line in enumerate(path.read_text().splitlines(), start=1):
        row = json.loads(line)
        case_id = row.get("case_id")
        if not isinstance(case_id, str) or not case_id:
            raise ValueError(f"missing case_id at {path}:{line_number}")
        if case_id in result:
            raise ValueError(f"duplicate case_id {case_id} in {path}")
        result[case_id] = row
    return result


def _nearest_rank(values: list[int], percentile: int) -> int:
    if not values:
        raise ValueError("cannot aggregate an empty response set")
    values.sort()
    return values[math.ceil(len(values) * percentile / 100) - 1]


def _paired_sums(
    base: dict[str, dict[str, object]],
    reranker: dict[str, dict[str, object]],
    field: str,
) -> list[int]:
    durations: list[int] = []
    for case_id in sorted(base):
        left = base[case_id].get(field)
        right = reranker[case_id].get(field)
        if (
            not isinstance(left, int)
            or isinstance(left, bool)
            or not isinstance(right, int)
            or isinstance(right, bool)
            or left < 0
            or right < 0
        ):
            raise ValueError(f"missing or invalid {field} for {case_id}")
        durations.append(left + right)
    return durations


def combine(base_path: Path, reranker_path: Path) -> dict[str, object]:
    base = _load(base_path)
    reranker = _load(reranker_path)
    if base.keys() != reranker.keys():
        raise ValueError("base and reranker case ID sets differ")
    engine_durations = _paired_sums(base, reranker, "engine_duration_ns")
    request_durations = _paired_sums(base, reranker, "duration_ns")
    return {
        "schema_version": 1,
        "method": "paired sum of saved base and trace-reranker durations",
        "sample_count": len(engine_durations),
        "base_responses": {"path": str(base_path), "sha256": _digest(base_path)},
        "reranker_responses": {
            "path": str(reranker_path),
            "sha256": _digest(reranker_path),
        },
        "combined_engine_latency_p50_ns": _nearest_rank(engine_durations.copy(), 50),
        "combined_engine_latency_p95_ns": _nearest_rank(engine_durations.copy(), 95),
        "combined_engine_latency_p99_ns": _nearest_rank(engine_durations.copy(), 99),
        "combined_request_latency_p50_ns": _nearest_rank(request_durations.copy(), 50),
        "combined_request_latency_p95_ns": _nearest_rank(request_durations.copy(), 95),
        "combined_request_latency_p99_ns": _nearest_rank(request_durations.copy(), 99),
    }


def _write_atomic(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(dir=path.parent, prefix=path.name + ".")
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
    parser.add_argument("--base", type=Path, required=True)
    parser.add_argument("--reranker", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    arguments = parser.parse_args()
    _write_atomic(arguments.output, combine(arguments.base, arguments.reranker))
    print(arguments.output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
