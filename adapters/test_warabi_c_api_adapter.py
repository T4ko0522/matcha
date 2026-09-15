import ctypes
import importlib.util
import io
import json
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("warabi_c_api_adapter.py")
SPEC = importlib.util.spec_from_file_location("warabi_c_api_adapter", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
ADAPTER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ADAPTER)


class FakeLibrary:
    def __init__(self, *, candidates=None, init_error: str | None = None) -> None:
        self.candidates = candidates or []
        self.init_error = init_error
        self.freed_strings: list[int] = []
        self.freed_handles: list[int] = []
        self.convert_calls: list[tuple[bytes, bytes, int]] = []
        self._buffers: list[ctypes.Array[ctypes.c_char]] = []

    def _owned_string(self, value: str) -> int:
        buffer = ctypes.create_string_buffer(value.encode("utf-8"))
        self._buffers.append(buffer)
        return ctypes.addressof(buffer)

    def ime_engine_new(self, dictionary, model, error) -> int | None:
        if self.init_error is not None:
            error._obj.value = self._owned_string(self.init_error)
            return None
        self.dictionary = dictionary
        self.model = model
        return 41

    def ime_engine_convert(self, _handle, reading, context, limit) -> int:
        self.convert_calls.append((reading, context, limit))
        return self._owned_string(json.dumps(self.candidates, ensure_ascii=False))

    def ime_string_free(self, value) -> None:
        self.freed_strings.append(value.value if hasattr(value, "value") else value)

    def ime_engine_free(self, handle) -> None:
        self.freed_handles.append(handle.value if hasattr(handle, "value") else handle)


class WarabiAdapterTest(unittest.TestCase):
    def test_normalizes_reading_for_warabi(self) -> None:
        self.assertEqual(
            ADAPTER.normalize_reading("セイネンシ、ＡＢＣヽヾ"),
            "せいねんし、abcゝゞ",
        )

    def test_serves_descriptor_and_converts_candidates(self) -> None:
        library = FakeLibrary(
            candidates=[
                {
                    "text": "今日は晴れ",
                    "search_cost": 120,
                    "kind": "exact",
                    "whole_exact": True,
                    "blended_score": 0.75,
                },
                {
                    "text": "京は晴れ",
                    "search_cost": 180,
                    "kind": "compound",
                    "whole_exact": False,
                    "blended_score": None,
                },
            ]
        )
        input_stream = io.StringIO(
            json.dumps(
                {
                    "case_id": "case-1",
                    "request_id": "request-1",
                    "mode": "classical",
                    "reading": "セイネンシ、ＡＢＣ",
                    "left_context": "東京は",
                    "candidate_limit": 5,
                    "deadline_ms": 1000,
                }
            )
            + "\n"
        )
        output_stream = io.StringIO()

        result = ADAPTER.run_adapter(
            library,
            Path("dictionary.sqlite3"),
            Path("reranker"),
            "warabi-test",
            input_stream,
            output_stream,
        )

        self.assertEqual(result, 0)
        lines = [json.loads(line) for line in output_stream.getvalue().splitlines()]
        self.assertEqual(lines[0]["score_order"], "higher-is-better")
        self.assertEqual(lines[0]["score_stage"], "final-ranking")
        self.assertTrue(lines[0]["capabilities"]["left_context"])
        self.assertFalse(lines[0]["capabilities"]["prediction"])
        self.assertEqual(lines[1]["status"], "success")
        self.assertEqual(
            lines[1]["candidates"],
            [
                {
                    "text": "今日は晴れ",
                    "unit": "full-text",
                    "score": 0.75,
                    "boundaries": None,
                    "source": "warabi:exact:whole-exact",
                },
                {
                    "text": "京は晴れ",
                    "unit": "full-text",
                    "score": None,
                    "boundaries": None,
                    "source": "warabi:compound",
                },
            ],
        )
        self.assertIsInstance(lines[1]["engine_duration_ns"], int)
        self.assertGreaterEqual(lines[1]["engine_duration_ns"], 0)
        self.assertEqual(
            library.convert_calls,
            [("せいねんし、abc".encode(), "東京は".encode(), 5)],
        )
        self.assertEqual(len(library.freed_strings), 1)
        self.assertEqual(library.freed_handles, [41])

    def test_algorithmic_mode_uses_search_cost_and_lower_score_order(self) -> None:
        library = FakeLibrary(
            candidates=[
                {
                    "text": "変換",
                    "search_cost": 42,
                    "kind": "exact",
                    "whole_exact": True,
                    "blended_score": 99.0,
                }
            ]
        )
        input_stream = io.StringIO(
            '{"case_id":"c","request_id":"r","reading":"へんかん",'
            '"candidate_limit":1}\n'
        )
        output_stream = io.StringIO()

        ADAPTER.run_adapter(
            library,
            Path("dictionary.sqlite3"),
            None,
            "algorithmic-test",
            input_stream,
            output_stream,
        )

        descriptor, response = map(json.loads, output_stream.getvalue().splitlines())
        self.assertEqual(descriptor["score_order"], "lower-is-better")
        self.assertEqual(response["candidates"][0]["score"], 42)
        self.assertIsNone(library.model)

    def test_frees_initialization_error_string(self) -> None:
        library = FakeLibrary(init_error="辞書を開けません")

        with self.assertRaisesRegex(RuntimeError, "辞書を開けません"):
            ADAPTER.run_adapter(
                library,
                Path("missing.sqlite3"),
                None,
                "failed-test",
                io.StringIO(),
                io.StringIO(),
            )

        self.assertEqual(len(library.freed_strings), 1)
        self.assertEqual(library.freed_handles, [])

    def test_reports_request_error_and_keeps_the_session_alive(self) -> None:
        library = FakeLibrary(candidates=[{"text": "missing fields"}])
        input_stream = io.StringIO(
            '{"case_id":"bad","request_id":"r1","reading":"x",'
            '"candidate_limit":1}\n'
            '{"case_id":"missing-reading","request_id":"r2",'
            '"candidate_limit":1}\n'
        )
        output_stream = io.StringIO()

        ADAPTER.run_adapter(
            library,
            Path("dictionary.sqlite3"),
            None,
            "request-error-test",
            input_stream,
            output_stream,
        )

        _, first, second = map(json.loads, output_stream.getvalue().splitlines())
        self.assertEqual(first["case_id"], "bad")
        self.assertEqual(first["status"], "error")
        self.assertIn("kind", first["error"])
        self.assertEqual(second["case_id"], "missing-reading")
        self.assertEqual(second["status"], "error")
        self.assertEqual(len(library.freed_strings), 1)
        self.assertEqual(library.freed_handles, [41])


if __name__ == "__main__":
    unittest.main()
