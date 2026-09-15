import importlib.util
import json
import tempfile
import textwrap
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("measure_adapter_runtime.py")
SPEC = importlib.util.spec_from_file_location("measure_adapter_runtime", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
MEASURE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MEASURE)


class MeasureAdapterRuntimeTest(unittest.TestCase):
    def test_measures_descriptor_first_response_and_memory(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            adapter = Path(directory) / "fake_adapter.py"
            adapter.write_text(
                textwrap.dedent(
                    """
                    import json, sys, time
                    time.sleep(0.01)
                    print(json.dumps({"engine_id":"fake"}), flush=True)
                    request=json.loads(sys.stdin.readline())
                    print(json.dumps({
                      "case_id":request["case_id"], "request_id":request["request_id"],
                      "status":"success", "candidates":[], "truncated":False,
                      "error":None, "duration_ns":None, "engine_duration_ns":7
                    }), flush=True)
                    """
                )
            )
            result = MEASURE.measure(
                ["python3", str(adapter)],
                {"case_id": "c", "request_id": "r"},
                2.0,
                2.0,
            )

        self.assertEqual(result["descriptor"]["engine_id"], "fake")
        self.assertEqual(result["response"]["status"], "success")
        self.assertGreater(result["startup_ns"], 0)
        self.assertGreater(result["first_request_ns"], 0)
        self.assertEqual(result["engine_duration_ns"], 7)
        self.assertGreater(result["peak_rss_kb"], 0)

    def test_rejects_non_success_response(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            adapter = Path(directory) / "fake_adapter.py"
            adapter.write_text(
                "import json,sys\nprint('{}',flush=True)\n"
                "sys.stdin.readline()\n"
                "print(json.dumps({'status':'error','error':'bad'}),flush=True)\n"
            )
            with self.assertRaisesRegex(RuntimeError, "bad"):
                MEASURE.measure(
                    ["python3", str(adapter)],
                    {"case_id": "c", "request_id": "r"},
                    2.0,
                    2.0,
                )


if __name__ == "__main__":
    unittest.main()
