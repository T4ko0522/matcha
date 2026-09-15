import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path


ADAPTERS = Path(__file__).parent
sys.path.insert(0, str(ADAPTERS))
SPEC = importlib.util.spec_from_file_location(
    "mozc_learning_benchmark", ADAPTERS / "mozc_learning_benchmark.py"
)
assert SPEC is not None and SPEC.loader is not None
BENCHMARK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BENCHMARK)


class FakeHelper:
    def __init__(self, shared_state: dict[str, int]):
        self.shared_state = shared_state
        self.commits: list[tuple[str, int]] = []
        self.closed = False
        self.version = "mock-1"

    def get_candidates(self, reading: str) -> list[str]:
        if reading == "missing":
            return ["一位だけ"]
        if reading.startswith("control"):
            return [f"{reading}-top", f"{reading}-second"]
        candidates = [f"{reading}-top", f"{reading}-target", f"{reading}-third"]
        if self.shared_state.get(reading, 0) > 0:
            candidates[0], candidates[1] = candidates[1], candidates[0]
        return candidates

    def commit_candidate(self, reading: str, down_count: int, target: str) -> None:
        self.commits.append((reading, down_count))
        candidates = self.get_candidates(reading)
        if candidates[down_count] != target:
            raise ValueError("committed candidate differs from target")
        self.shared_state[reading] = self.shared_state.get(reading, 0) + 1

    def close(self) -> None:
        self.closed = True


class FakeFactory:
    def __init__(self):
        self.state: dict[str, int] = {}
        self.instances: list[FakeHelper] = []

    def __call__(self, _profile: Path) -> FakeHelper:
        helper = FakeHelper(self.state)
        self.instances.append(helper)
        return helper


class MozcLearningBenchmarkTest(unittest.TestCase):
    def test_extracts_only_single_segment_candidates_in_engine_rank_order(self) -> None:
        response = (
            '((output . ((preedit . ((segment ((value . "変換")(key . "へんかん")))))'
            '(all-candidate-words . ((focused-index . 0)(size . 4)(candidates '
            '((index . 2)(value . "返還")(num-segments-in-candidate . 1))'
            '((index . 0)(value . "変換")(num-segments-in-candidate . 1))'
            '((index . 3)(value . "変換する")(num-segments-in-candidate . 2))'
            '((index . 1)(value . "へんかん")(num-segments-in-candidate . 1))))))))'
        )
        self.assertEqual(
            BENCHMARK.extract_single_segment_candidates(response),
            ["変換", "へんかん", "返還"],
        )
        multi_segment = (
            '((output . ((preedit . ((segment ((value . "今日"))((value . "は")))))'
            '(all-candidate-words . ((candidates '
            '((index . 0)(value . "今日")(num-segments-in-candidate . 1))))))))'
        )
        with self.assertRaisesRegex(ValueError, "single segment"):
            BENCHMARK.extract_single_segment_candidates(multi_segment)

    def test_rejects_candidate_without_required_all_candidate_metadata(self) -> None:
        response = (
            '((output . ((preedit . ((segment ((value . "変換")))))'
            '(all-candidate-words . ((candidates '
            '((index . 0)(value . "変換"))))))))'
        )
        with self.assertRaisesRegex(ValueError, "num-segments-in-candidate"):
            BENCHMARK.extract_single_segment_candidates(response)

    def test_extracts_committed_result_and_rejects_a_different_target(self) -> None:
        response = '((output . ((result . ((value . "返還"))))))'
        self.assertEqual(BENCHMARK.extract_committed_value(response), "返還")
        with self.assertRaisesRegex(ValueError, "differs from target"):
            BENCHMARK.validate_committed_target(response, "変換")

    def test_helper_rejects_commit_response_for_a_different_candidate(self) -> None:
        helper = object.__new__(BENCHMARK.MozcLearningHelper)
        commands: list[str] = []
        helper.create_session = lambda: 7
        helper._start_conversion = lambda _session_id, _reading: ""

        def command(value: str) -> str:
            commands.append(value)
            if value == "SendKey 7 enter":
                return '((output . ((result . ((value . "別候補"))))))'
            return "((output . ()))"

        helper.command = command
        with self.assertRaisesRegex(ValueError, "differs from target"):
            helper.commit_candidate("へんかん", 1, "変換")
        self.assertEqual(
            commands,
            ["SendKey 7 down", "SendKey 7 enter", "DeleteSession 7"],
        )

    def test_records_rank_improvement_across_session_and_restart_without_control_drift(self) -> None:
        factory = FakeFactory()
        records = [
            {"id": "learn-1", "reading": "learning", "role": "learning"},
            {"id": "control-1", "reading": "control-a", "role": "control"},
        ]
        with tempfile.TemporaryDirectory() as directory:
            artifact = BENCHMARK.run_learning_benchmark(
                records, factory, Path(directory)
            )

        case = artifact["learning_cases"][0]
        self.assertEqual(case["status"], "success")
        self.assertEqual(case["target"], "learning-target")
        self.assertEqual(case["baseline_rank"], 2)
        self.assertEqual(case["new_session_rank"], 1)
        self.assertEqual(case["restart_rank"], 1)
        self.assertEqual(len(factory.instances), 2)
        self.assertEqual(
            factory.instances[0].commits,
            [("learning", 1)] + [("learning", 0)] * (BENCHMARK.COMMIT_REPETITIONS - 1),
        )
        self.assertEqual(artifact["controls"][0]["baseline_top1"], "control-a-top")
        self.assertEqual(artifact["controls"][0]["restart_top1"], "control-a-top")
        self.assertEqual(artifact["gate"]["decision"], "pass")

    def test_target_absence_remains_a_failed_sample_and_holds_gate(self) -> None:
        factory = FakeFactory()
        records = [{"id": "missing", "reading": "missing", "role": "learning"}]
        with tempfile.TemporaryDirectory() as directory:
            artifact = BENCHMARK.run_learning_benchmark(
                records, factory, Path(directory)
            )
        self.assertEqual(len(artifact["learning_cases"]), 1)
        self.assertEqual(artifact["learning_cases"][0]["status"], "error")
        self.assertEqual(artifact["learning_cases"][0]["reason"], "target-rank-missing")
        self.assertEqual(artifact["summary"]["learning_sample_count"], 1)
        self.assertEqual(artifact["gate"]["decision"], "hold")

    def test_explicit_profile_must_be_an_empty_real_directory(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            profile = Path(directory)
            (profile / "existing").write_text("live", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "empty"):
                BENCHMARK.validate_explicit_profile(profile)

    def test_atomic_output_refuses_to_replace_an_existing_artifact(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "result.json"
            output.write_text("owned", encoding="utf-8")
            with self.assertRaises(FileExistsError):
                BENCHMARK.write_json_atomic(output, {"value": 1})
            self.assertEqual(output.read_text(encoding="utf-8"), "owned")


if __name__ == "__main__":
    unittest.main()
