#!/usr/bin/env python3
"""Deterministic, isolated benchmark for Mozc user learning persistence."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import selectors
import subprocess
import tempfile
from pathlib import Path
from typing import Any, Callable, Protocol

from mozc_emacs_adapter import assoc, katakana_to_hiragana, parse_sexpr


SCHEMA_VERSION = 1
TARGET_RANK = 2
COMMIT_REPETITIONS = 5
MIN_PERSISTENCE_SUCCESS_RATE = 0.80
MIN_RANK_IMPROVEMENT_RATE = 0.80
MIN_CONTROL_TOP1_UNCHANGED_RATE = 0.99
MAX_CRASH_TIMEOUT_COUNT = 0
COMMAND_TIMEOUT_SECONDS = 5.0


class LearningHelper(Protocol):
    version: str

    def get_candidates(self, reading: str) -> list[str]: ...

    def commit_candidate(self, reading: str, down_count: int, target: str) -> None: ...

    def close(self) -> None: ...


class HelperFailure(RuntimeError):
    def __init__(self, kind: str, message: str):
        super().__init__(message)
        self.kind = kind


def extract_single_segment_candidates(response_line: str) -> list[str]:
    """Extract candidate values after rejecting multi-segment conversion."""
    response = parse_sexpr(response_line)
    output = assoc(response, "output")
    preedit = assoc(output, "preedit") if isinstance(output, list) else None
    segments = assoc(preedit, "segment") if isinstance(preedit, list) else None
    if not isinstance(segments, list) or len(segments) != 1:
        raise ValueError("conversion must contain exactly one single segment")
    all_candidates = (
        assoc(output, "all-candidate-words") if isinstance(output, list) else None
    )
    raw_candidates = (
        assoc(all_candidates, "candidates")
        if isinstance(all_candidates, list)
        else None
    )
    if not isinstance(raw_candidates, list):
        raise ValueError("Mozc response has no candidate list")
    indexed: list[tuple[int, str]] = []
    for candidate in raw_candidates:
        if not isinstance(candidate, list):
            raise ValueError("invalid Mozc candidate")
        raw_index = assoc(candidate, "index")
        value = assoc(candidate, "value")
        raw_segment_count = assoc(candidate, "num-segments-in-candidate")
        if not isinstance(raw_index, str):
            raise ValueError("Mozc candidate lacks index")
        if not isinstance(value, str):
            raise ValueError("Mozc candidate lacks value")
        if not isinstance(raw_segment_count, str):
            raise ValueError("Mozc candidate lacks num-segments-in-candidate")
        try:
            index = int(raw_index)
            segment_count = int(raw_segment_count)
        except ValueError as error:
            raise ValueError("Mozc candidate has invalid numeric metadata") from error
        if index < 0 or segment_count < 1:
            raise ValueError("Mozc candidate has invalid numeric metadata")
        if segment_count == 1:
            indexed.append((index, value))
    indexed.sort(key=lambda item: item[0])
    if len({index for index, _ in indexed}) != len(indexed):
        raise ValueError("Mozc candidate indices are duplicated")
    return [value for _, value in indexed]


def extract_committed_value(response_line: str) -> str:
    """Extract the value Mozc reports after committing a candidate."""
    response = parse_sexpr(response_line)
    output = assoc(response, "output")
    result = assoc(output, "result") if isinstance(output, list) else None
    value = assoc(result, "value") if isinstance(result, list) else None
    if not isinstance(value, str):
        raise ValueError("Mozc commit response has no result value")
    return value


def validate_committed_target(response_line: str, target: str) -> None:
    committed = extract_committed_value(response_line)
    if committed != target:
        raise ValueError(
            f"committed candidate differs from target: {committed!r} != {target!r}"
        )


class MozcLearningHelper:
    def __init__(self, executable: Path, profile: Path, timeout: float):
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
        if self.process.stdin is None or self.process.stdout is None:
            raise HelperFailure("crash", "Mozc helper pipes were not created")
        self.input = self.process.stdin
        self.output = self.process.stdout
        self.timeout = timeout
        self.event_id = 0
        greeting = self._readline()
        version = re.search(r'\(version \. "([^"]+)"\)', greeting)
        if version is None:
            raise HelperFailure("crash", "Mozc helper did not report its version")
        self.version = version.group(1)

    def command(self, command: str) -> str:
        if self.process.poll() is not None:
            raise HelperFailure("crash", "Mozc helper exited unexpectedly")
        try:
            self.input.write(f"({self.event_id} {command})\n")
            self.input.flush()
        except BrokenPipeError as error:
            raise HelperFailure("crash", "Mozc helper pipe closed") from error
        self.event_id += 1
        return self._readline()

    def create_session(self) -> int:
        response = self.command("CreateSession")
        match = re.search(r"\(emacs-session-id \. ([0-9]+)\)", response)
        if match is None:
            raise HelperFailure("crash", "Mozc helper did not create a session")
        return int(match.group(1))

    def get_candidates(self, reading: str) -> list[str]:
        session_id = self.create_session()
        try:
            converted = self._start_conversion(session_id, reading)
            return extract_single_segment_candidates(converted)
        finally:
            self.command(f"DeleteSession {session_id}")

    def commit_candidate(self, reading: str, down_count: int, target: str) -> None:
        session_id = self.create_session()
        try:
            self._start_conversion(session_id, reading)
            for _ in range(down_count):
                self.command(f"SendKey {session_id} down")
            committed = self.command(f"SendKey {session_id} enter")
            validate_committed_target(committed, target)
        finally:
            self.command(f"DeleteSession {session_id}")

    def close(self) -> None:
        if self.process.poll() is None:
            self.input.close()
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()

    def _start_conversion(self, session_id: int, reading: str) -> str:
        key_string = json.dumps(katakana_to_hiragana(reading), ensure_ascii=False)
        self.command(f"SendKey {session_id} 97 {key_string}")
        return self.command(f"SendKey {session_id} space")

    def _readline(self) -> str:
        selector = selectors.DefaultSelector()
        selector.register(self.output, selectors.EVENT_READ)
        try:
            if not selector.select(self.timeout):
                raise HelperFailure("timeout", "Mozc helper response timed out")
            line = self.output.readline()
        finally:
            selector.close()
        if not line:
            raise HelperFailure("crash", "Mozc helper exited unexpectedly")
        return line.rstrip("\n")


def validate_explicit_profile(profile: Path) -> None:
    if profile.is_symlink() or not profile.is_dir():
        raise ValueError("--profile must name an existing real directory")
    if any(profile.iterdir()):
        raise ValueError("--profile directory must be empty")


def load_readings(path: Path) -> list[dict[str, str]]:
    records: list[dict[str, str]] = []
    identifiers: set[str] = set()
    with path.open(encoding="utf-8") as source:
        for line_number, line in enumerate(source, 1):
            try:
                record = json.loads(line)
            except json.JSONDecodeError as error:
                raise ValueError(f"invalid JSON at line {line_number}: {error}") from error
            if set(record) != {"id", "reading", "role"}:
                raise ValueError(f"invalid fields at line {line_number}")
            if not all(isinstance(record[key], str) and record[key] for key in record):
                raise ValueError(f"empty or non-string field at line {line_number}")
            if record["role"] not in {"learning", "control"}:
                raise ValueError(f"invalid role at line {line_number}")
            if record["id"] in identifiers:
                raise ValueError(f"duplicate id at line {line_number}")
            identifiers.add(record["id"])
            records.append(record)
    return records


def run_learning_benchmark(
    records: list[dict[str, str]],
    helper_factory: Callable[[Path], LearningHelper],
    profile: Path,
    build_id: str | None = None,
) -> dict[str, Any]:
    learning = [record for record in records if record["role"] == "learning"]
    controls = [record for record in records if record["role"] == "control"]
    cases = [_new_learning_case(record) for record in learning]
    control_results = [_new_control(record) for record in controls]
    failures: list[str] = []

    first = helper_factory(profile)
    first_version = first.version
    try:
        for case in cases:
            _capture_learning_baseline(first, case, failures)
        for control in control_results:
            _capture_control_baseline(first, control, failures)
        for case in cases:
            if case["status"] != "pending":
                continue
            _train_case(first, case, failures)
        for case in cases:
            if case["status"] != "pending":
                continue
            _capture_rank(first, case, "new_session_rank", "new-session", failures)
    finally:
        first.close()

    restarted = helper_factory(profile)
    restarted_version = restarted.version
    try:
        for case in cases:
            if case["status"] != "pending":
                continue
            _capture_rank(restarted, case, "restart_rank", "restart", failures)
            if case["status"] == "pending":
                case["status"] = "success"
                case["reason"] = None
        for control in control_results:
            _capture_control_restart(restarted, control, failures)
    finally:
        restarted.close()

    summary = _summarize(cases, control_results, failures)
    return {
        "schema_version": SCHEMA_VERSION,
        "build_id": build_id or f"mozc-{first_version}",
        "helper_versions": {"initial": first_version, "restarted": restarted_version},
        "input_sha256": _hash_records(records),
        "constants": {
            "target_rank": TARGET_RANK,
            "commit_repetitions": COMMIT_REPETITIONS,
            "minimum_persistence_success_rate": MIN_PERSISTENCE_SUCCESS_RATE,
            "minimum_rank_improvement_rate": MIN_RANK_IMPROVEMENT_RATE,
            "minimum_control_top1_unchanged_rate": MIN_CONTROL_TOP1_UNCHANGED_RATE,
            "maximum_crash_timeout_count": MAX_CRASH_TIMEOUT_COUNT,
            "command_timeout_seconds": COMMAND_TIMEOUT_SECONDS,
        },
        "learning_cases": cases,
        "controls": control_results,
        "summary": summary,
        "gate": _gate(summary),
    }


def _new_learning_case(record: dict[str, str]) -> dict[str, Any]:
    return {
        **record,
        "status": "pending",
        "reason": None,
        "baseline_candidates": None,
        "target": None,
        "baseline_rank": None,
        "new_session_rank": None,
        "restart_rank": None,
    }


def _new_control(record: dict[str, str]) -> dict[str, Any]:
    return {
        **record,
        "status": "pending",
        "reason": None,
        "baseline_top1": None,
        "restart_top1": None,
    }


def _capture_learning_baseline(
    helper: LearningHelper, case: dict[str, Any], failures: list[str]
) -> None:
    try:
        candidates = helper.get_candidates(case["reading"])
        case["baseline_candidates"] = candidates
        if len(candidates) < TARGET_RANK:
            case["status"] = "error"
            case["reason"] = "target-rank-missing"
            return
        case["target"] = candidates[TARGET_RANK - 1]
        case["baseline_rank"] = TARGET_RANK
    except Exception as error:  # failures remain measured samples
        _record_failure(case, error, "baseline", failures)


def _capture_control_baseline(
    helper: LearningHelper, control: dict[str, Any], failures: list[str]
) -> None:
    try:
        candidates = helper.get_candidates(control["reading"])
        if not candidates:
            raise ValueError("control has no candidates")
        control["baseline_top1"] = candidates[0]
    except Exception as error:
        _record_failure(control, error, "control-baseline", failures)


def _train_case(
    helper: LearningHelper, case: dict[str, Any], failures: list[str]
) -> None:
    try:
        for _ in range(COMMIT_REPETITIONS):
            candidates = helper.get_candidates(case["reading"])
            target = case["target"]
            if target not in candidates:
                case["status"] = "error"
                case["reason"] = "target-missing-commit"
                return
            helper.commit_candidate(case["reading"], candidates.index(target), target)
    except Exception as error:
        _record_failure(case, error, "commit", failures)


def _capture_rank(
    helper: LearningHelper,
    case: dict[str, Any],
    field: str,
    phase: str,
    failures: list[str],
) -> None:
    try:
        candidates = helper.get_candidates(case["reading"])
        target = case["target"]
        if target not in candidates:
            case["status"] = "error"
            case["reason"] = f"target-missing-{phase}"
            return
        case[field] = candidates.index(target) + 1
    except Exception as error:
        _record_failure(case, error, phase, failures)


def _capture_control_restart(
    helper: LearningHelper, control: dict[str, Any], failures: list[str]
) -> None:
    if control["status"] != "pending":
        return
    try:
        candidates = helper.get_candidates(control["reading"])
        if not candidates:
            raise ValueError("control has no candidates")
        control["restart_top1"] = candidates[0]
        control["status"] = "success"
    except Exception as error:
        _record_failure(control, error, "control-restart", failures)


def _record_failure(
    sample: dict[str, Any], error: Exception, phase: str, failures: list[str]
) -> None:
    kind = error.kind if isinstance(error, HelperFailure) else "error"
    sample["status"] = "error"
    sample["reason"] = f"{phase}-{kind}: {error}"
    if kind in {"crash", "timeout"}:
        failures.append(kind)


def _summarize(
    cases: list[dict[str, Any]],
    controls: list[dict[str, Any]],
    failures: list[str],
) -> dict[str, Any]:
    improved = sum(
        1
        for case in cases
        if case["status"] == "success"
        and case["new_session_rank"] < case["baseline_rank"]
    )
    persisted = sum(
        1
        for case in cases
        if case["status"] == "success" and case["restart_rank"] < case["baseline_rank"]
    )
    unchanged = sum(
        1
        for control in controls
        if control["status"] == "success"
        and control["restart_top1"] == control["baseline_top1"]
    )
    return {
        "learning_sample_count": len(cases),
        "control_sample_count": len(controls),
        "successful_learning_sample_count": sum(case["status"] == "success" for case in cases),
        "persistence_success_rate": _rate(persisted, len(cases)),
        "rank_improvement_rate": _rate(improved, len(cases)),
        "control_top1_unchanged_rate": _rate(unchanged, len(controls)),
        "crash_timeout_count": len(failures),
        "crash_count": failures.count("crash"),
        "timeout_count": failures.count("timeout"),
    }


def _gate(summary: dict[str, Any]) -> dict[str, Any]:
    checks = {
        "persistence": _meets(summary["persistence_success_rate"], MIN_PERSISTENCE_SUCCESS_RATE),
        "rank_improvement": _meets(summary["rank_improvement_rate"], MIN_RANK_IMPROVEMENT_RATE),
        "control_stability": _meets(
            summary["control_top1_unchanged_rate"], MIN_CONTROL_TOP1_UNCHANGED_RATE
        ),
        "crash_timeout": summary["crash_timeout_count"] <= MAX_CRASH_TIMEOUT_COUNT,
    }
    return {"decision": "pass" if all(checks.values()) else "hold", "checks": checks}


def _meets(value: float | None, minimum: float) -> bool:
    return value is not None and value >= minimum


def _rate(numerator: int, denominator: int) -> float | None:
    return numerator / denominator if denominator else None


def _hash_records(records: list[dict[str, str]]) -> str:
    canonical = b"".join(
        json.dumps(record, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode()
        + b"\n"
        for record in records
    )
    return hashlib.sha256(canonical).hexdigest()


def write_json_atomic(path: Path, value: dict[str, Any]) -> None:
    if path.exists():
        raise FileExistsError(f"output already exists: {path}")
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    temporary = Path(temporary_name)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as output:
            json.dump(value, output, ensure_ascii=False, indent=2, sort_keys=True)
            output.write("\n")
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, path)
    except BaseException:
        temporary.unlink(missing_ok=True)
        raise


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--helper", type=Path, required=True)
    parser.add_argument("--readings", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--profile", type=Path)
    parser.add_argument("--build-id")
    arguments = parser.parse_args()
    records = load_readings(arguments.readings)

    temporary_profile: tempfile.TemporaryDirectory[str] | None = None
    if arguments.profile is None:
        temporary_profile = tempfile.TemporaryDirectory(prefix="matcha-mozc-learning-")
        profile = Path(temporary_profile.name)
    else:
        validate_explicit_profile(arguments.profile)
        profile = arguments.profile
    def factory(selected_profile: Path) -> MozcLearningHelper:
        return MozcLearningHelper(
            arguments.helper, selected_profile, COMMAND_TIMEOUT_SECONDS
        )
    try:
        artifact = run_learning_benchmark(records, factory, profile, arguments.build_id)
        write_json_atomic(arguments.output, artifact)
    finally:
        if temporary_profile is not None:
            temporary_profile.cleanup()
    print(json.dumps(artifact["summary"], ensure_ascii=False, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
