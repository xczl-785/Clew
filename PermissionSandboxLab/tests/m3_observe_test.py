"""Evidence classification tests, not real sandbox tests."""
import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from m3_observe import assess


class EvidenceTests(unittest.TestCase):
    def test_success_requires_completed_read_and_write_and_exact_bytes(self):
        result = {"exit_code": 0, "timed_out": False}
        events = [{"event": name} for name in ("started", "read_complete", "write_complete")]
        self.assertTrue(assess("allowed", result, events, {"out": "YQ=="}, {"out": "YQ=="}))
        self.assertFalse(assess("allowed", result, events, {"out": "Yg=="}, {"out": "YQ=="}))

    def test_startup_failure_is_not_access_denial(self):
        self.assertFalse(assess("outside", {"exit_code": 1}, [], {"out": None}, {"out": None}))

    def test_denial_requires_access_denied_hresult_and_exit(self):
        events = [{"event": "started"}, {"event": "write_denied", "hresult": -2147024891}]
        result = {"exit_code": 21, "timed_out": False}
        self.assertTrue(assess("outside", result, events, {"out": None}, {"out": None}))
        events[-1]["hresult"] = -2147024784  # Disk full is not access denied.
        self.assertFalse(assess("outside", result, events, {"out": None}, {"out": None}))
        events[-1]["hresult"] = -2147024891
        self.assertFalse(assess("outside", result, events, {"out": "YQ=="}, {"out": None}))
        result["timed_out"] = True
        self.assertFalse(assess("outside", result, events, {"out": None}, {"out": None}))

    def test_prior_effect_must_remain_and_event_order_must_match(self):
        events = [{"event": "started"}, {"event": "write_complete"},
                  {"event": "write_denied", "hresult": -2147024891}]
        result = {"exit_code": 21, "timed_out": False}
        expected = {"marker": "YQ==", "out": None}
        self.assertTrue(assess("partial", result, events, expected, expected))
        self.assertFalse(assess("partial", result, events, {"marker": None, "out": None}, expected))
        self.assertFalse(assess("partial", result, list(reversed(events)), expected, expected))


if __name__ == "__main__":
    unittest.main()
