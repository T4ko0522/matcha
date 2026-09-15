import importlib.util
import json
import tempfile
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("combine_trace_latency.py")
SPEC = importlib.util.spec_from_file_location("combine_trace_latency", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
COMBINE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(COMBINE)


class CombineTraceLatencyTest(unittest.TestCase):
    def test_sums_paired_engine_durations_with_nearest_rank(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            base = root / "base.jsonl"
            reranker = root / "reranker.jsonl"
            base.write_text(
                "\n".join(
                    json.dumps(
                        {
                            "case_id": f"c{i}",
                            "engine_duration_ns": i,
                            "duration_ns": i * 10,
                        }
                    )
                    for i in range(1, 101)
                )
                + "\n"
            )
            reranker.write_text(
                "\n".join(
                    json.dumps(
                        {
                            "case_id": f"c{i}",
                            "engine_duration_ns": i * 2,
                            "duration_ns": i * 20,
                        }
                    )
                    for i in range(1, 101)
                )
                + "\n"
            )
            result = COMBINE.combine(base, reranker)

        self.assertEqual(result["sample_count"], 100)
        self.assertEqual(result["combined_engine_latency_p50_ns"], 150)
        self.assertEqual(result["combined_engine_latency_p95_ns"], 285)
        self.assertEqual(result["combined_engine_latency_p99_ns"], 297)
        self.assertEqual(result["combined_request_latency_p50_ns"], 1500)
        self.assertEqual(result["combined_request_latency_p95_ns"], 2850)
        self.assertEqual(result["combined_request_latency_p99_ns"], 2970)

    def test_rejects_different_case_sets(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            base = root / "base.jsonl"
            reranker = root / "reranker.jsonl"
            base.write_text('{"case_id":"a","engine_duration_ns":1}\n')
            reranker.write_text('{"case_id":"b","engine_duration_ns":1}\n')
            with self.assertRaisesRegex(ValueError, "case ID sets differ"):
                COMBINE.combine(base, reranker)


if __name__ == "__main__":
    unittest.main()
