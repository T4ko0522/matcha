import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("warabi_trace_rerank_adapter.py")
SPEC = importlib.util.spec_from_file_location("warabi_trace_rerank_adapter", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
ADAPTER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ADAPTER)


class FakeScorer:
    def __init__(self, scores=None, error: Exception | None = None) -> None:
        self.scores = scores or []
        self.error = error
        self.calls: list[tuple[str, str, list[str]]] = []
        self.closed = False

    def score(self, context: str, reading: str, candidates: list[str]):
        self.calls.append((context, reading, candidates))
        if self.error is not None:
            raise self.error
        return self.scores, 1234

    def close(self) -> None:
        self.closed = True


def response(candidate_overrides=None):
    first = {
        "text": "変換",
        "unit": "full-text",
        "score": None,
        "boundaries": [2],
        "source": "hazkey-main-result",
    }
    if candidate_overrides:
        first.update(candidate_overrides)
    return {
        "case_id": "case-1",
        "request_id": "trace-request",
        "status": "success",
        "candidates": [
            first,
            {
                "text": "返還",
                "unit": "full-text",
                "score": -9.0,
                "boundaries": None,
                "source": None,
            },
            {
                "text": "編纂",
                "unit": "full-text",
                "score": 4.0,
                "boundaries": [],
                "source": "fixture",
            },
        ],
        "truncated": True,
        "error": None,
        "duration_ns": 999,
        "engine_duration_ns": 888,
    }


def request(**overrides):
    value = {
        "case_id": "case-1",
        "request_id": "request-1",
        "mode": "classical",
        "reading": "ヘンカンＡ",
        "left_context": "前の文",
        "candidate_limit": 2,
        "deadline_ms": 1000,
    }
    value.update(overrides)
    return value


class WarabiTraceRerankAdapterTest(unittest.TestCase):
    def test_reranks_trace_stably_and_preserves_candidate_metadata(self) -> None:
        scorer = FakeScorer([0.5, 0.8, 0.8])
        output = io.StringIO()

        ADAPTER.run_adapter(
            scorer,
            {"case-1": response()},
            "warabi-lite-test",
            True,
            io.StringIO(json.dumps(request(), ensure_ascii=False) + "\n"),
            output,
        )

        descriptor, result = map(json.loads, output.getvalue().splitlines())
        self.assertEqual(descriptor["engine_id"], "hazkey+warabi-v2-trace")
        self.assertTrue(descriptor["capabilities"]["left_context"])
        self.assertEqual(descriptor["score_order"], "higher-is-better")
        self.assertEqual(descriptor["score_stage"], "final-ranking")
        self.assertEqual(
            scorer.calls,
            [("前の文", "へんかんa", ["変換", "返還", "編纂"])],
        )
        self.assertEqual([item["text"] for item in result["candidates"]], ["返還", "編纂"])
        self.assertEqual(result["candidates"][0]["score"], 0.8)
        self.assertEqual(result["candidates"][0]["unit"], "full-text")
        self.assertIsNone(result["candidates"][0]["boundaries"])
        self.assertEqual(result["candidates"][0]["source"], "warabi-v2")
        self.assertEqual(result["candidates"][1]["source"], "fixture+warabi-v2")
        self.assertTrue(result["truncated"])
        self.assertEqual(result["engine_duration_ns"], 1234)
        self.assertIsNone(result["duration_ns"])
        self.assertTrue(scorer.closed)

    def test_omits_context_when_disabled(self) -> None:
        scorer = FakeScorer([1.0, 0.0, -1.0])
        output = io.StringIO()

        ADAPTER.run_adapter(
            scorer,
            {"case-1": response()},
            "warabi-no-context",
            False,
            io.StringIO(json.dumps(request(), ensure_ascii=False) + "\n"),
            output,
        )

        descriptor, _ = map(json.loads, output.getvalue().splitlines())
        self.assertFalse(descriptor["capabilities"]["left_context"])
        self.assertEqual(scorer.calls[0][0], "")

    def test_keeps_classical_order_when_reading_and_candidate_exceed_model_limit(self) -> None:
        trace = response()
        trace["candidates"][0]["text"] = "候" * 111
        scorer = FakeScorer([1.0, 0.0, -1.0])
        output = io.StringIO()

        ADAPTER.run_adapter(
            scorer,
            {"case-1": trace},
            "warabi-long-input",
            True,
            io.StringIO(
                json.dumps(request(reading="よ" * 110), ensure_ascii=False) + "\n"
            ),
            output,
        )

        _, result = map(json.loads, output.getvalue().splitlines())
        self.assertEqual(scorer.calls, [])
        self.assertEqual(
            [item["text"] for item in result["candidates"]],
            ["候" * 111, "返還"],
        )
        self.assertEqual(result["candidates"][0]["source"], "hazkey-main-result")
        self.assertEqual(result["engine_duration_ns"], 0)

    def test_reports_missing_trace_and_score_count_errors(self) -> None:
        missing_output = io.StringIO()
        missing_scorer = FakeScorer()
        ADAPTER.run_adapter(
            missing_scorer,
            {},
            "missing",
            False,
            io.StringIO(json.dumps(request()) + "\n"),
            missing_output,
        )
        _, missing = map(json.loads, missing_output.getvalue().splitlines())
        self.assertEqual(missing["status"], "error")
        self.assertIn("case-1", missing["error"])

        mismatch_output = io.StringIO()
        mismatch_scorer = FakeScorer([1.0])
        ADAPTER.run_adapter(
            mismatch_scorer,
            {"case-1": response()},
            "mismatch",
            False,
            io.StringIO(json.dumps(request()) + "\n"),
            mismatch_output,
        )
        _, mismatch = map(json.loads, mismatch_output.getvalue().splitlines())
        self.assertEqual(mismatch["status"], "error")
        self.assertIn("3 candidates", mismatch["error"])
        self.assertIn("1 scores", mismatch["error"])

    def test_reports_missing_candidate_text_and_scorer_termination(self) -> None:
        missing_text = response({"text": None})
        output = io.StringIO()
        ADAPTER.run_adapter(
            FakeScorer([1.0, 0.0, -1.0]),
            {"case-1": missing_text},
            "bad-candidate",
            False,
            io.StringIO(json.dumps(request()) + "\n"),
            output,
        )
        _, result = map(json.loads, output.getvalue().splitlines())
        self.assertEqual(result["status"], "error")
        self.assertIn("candidate 0", result["error"])

        terminated = io.StringIO()
        ADAPTER.run_adapter(
            FakeScorer(error=RuntimeError("scorer exited with status 9")),
            {"case-1": response()},
            "dead-scorer",
            False,
            io.StringIO(json.dumps(request()) + "\n"),
            terminated,
        )
        _, result = map(json.loads, terminated.getvalue().splitlines())
        self.assertEqual(result["status"], "error")
        self.assertIn("status 9", result["error"])

    def test_load_responses_rejects_duplicate_case_ids(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "responses.jsonl"
            row = json.dumps(response(), ensure_ascii=False)
            path.write_text(row + "\n" + row + "\n", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "duplicate.*case-1"):
                ADAPTER.load_responses(path)


if __name__ == "__main__":
    unittest.main()
