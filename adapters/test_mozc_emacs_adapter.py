import importlib.util
import unittest
from pathlib import Path


MODULE_PATH = Path(__file__).with_name("mozc_emacs_adapter.py")
SPEC = importlib.util.spec_from_file_location("mozc_emacs_adapter", MODULE_PATH)
assert SPEC is not None and SPEC.loader is not None
ADAPTER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ADAPTER)


class MozcAdapterTest(unittest.TestCase):
    def test_converts_full_width_katakana_without_changing_punctuation(self) -> None:
        self.assertEqual(
            ADAPTER.katakana_to_hiragana("キョウ、ヴァージョン"),
            "きょう、ゔぁーじょん",
        )

    def test_extracts_full_preedit_and_reading_boundaries(self) -> None:
        response = (
            '((emacs-event-id . 2)(emacs-session-id . 1)(output . '
            '((preedit . ((cursor . 6)(segment '
            '((annotation . highlight)(value . "今日は")(key . "きょうは"))'
            '((annotation . underline)(value . "晴れる")(key . "はれる"))))))))'
        )

        value, boundaries = ADAPTER.extract_preedit(response)

        self.assertEqual(value, "今日は晴れる")
        self.assertEqual(boundaries, [4])


if __name__ == "__main__":
    unittest.main()
