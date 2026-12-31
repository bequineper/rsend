import signal
import subprocess
import unittest
from unittest import mock

import benchmark_drive as bench

class BudgetTests(unittest.TestCase):
    def test_threshold_prevents_launch(self):
        budget = mock.Mock()
        budget.used.return_value = bench.CAP
        with mock.patch.object(bench.subprocess, "Popen") as popen:
            with self.assertRaisesRegex(RuntimeError, "traffic threshold"):
                bench.checked_run(["unused"], budget)
            popen.assert_not_called()

    def test_threshold_during_run_terminates_group(self):
        budget = mock.Mock()
        budget.used.side_effect = [0, bench.CAP]
        proc = mock.Mock(pid=123)
        proc.communicate.side_effect = [subprocess.TimeoutExpired("unused", 0.5), (b"", b"")]
        with mock.patch.object(bench.subprocess, "Popen", return_value=proc), mock.patch.object(bench.os, "killpg") as kill:
            with self.assertRaisesRegex(RuntimeError, "traffic threshold"):
                bench.checked_run(["unused"], budget)
            kill.assert_called_once_with(123, signal.SIGTERM)

    def test_timeout_is_distinct_and_terminates_group(self):
        budget = mock.Mock()
        budget.used.return_value = 0
        proc = mock.Mock(pid=123)
        proc.communicate.side_effect = [subprocess.TimeoutExpired("unused", 0.5), (b"", b"")]
        with mock.patch.object(bench.subprocess, "Popen", return_value=proc), mock.patch.object(bench.os, "killpg") as kill, mock.patch.object(bench.time, "monotonic", side_effect=[0, 1801]):
            with self.assertRaisesRegex(RuntimeError, "command timeout"):
                bench.checked_run(["unused"], budget)
            kill.assert_called_once_with(123, signal.SIGTERM)

    def test_counter_reset_fails_closed(self):
        with mock.patch.object(bench, "counters", side_effect=[{"en0": (100, 200)}, {"en0": (99, 200)}]):
            budget = bench.Budget()
            with self.assertRaisesRegex(RuntimeError, "reset or disappeared"):
                budget.used()

if __name__ == "__main__":
    unittest.main()
