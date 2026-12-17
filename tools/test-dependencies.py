"""Offline dependency policy regression tests."""
from contextlib import redirect_stdout
import io
from pathlib import Path
import runpy
from tempfile import TemporaryDirectory
import unittest

policy = runpy.run_path(str(Path(__file__).with_name("check-dependencies.py")))


class DependencyPolicy(unittest.TestCase):
    def test_known_debt_is_exact_and_workspace_specific(self):
        package = {"name": "crypto-bigint", "version": "0.5.5"}
        entry = {"package": package, "advisory": {"id": "RUSTSEC-2026-0387"}}
        report = {"database": {"advisory-count": 100}, "settings": {"ignore": []},
                  "vulnerabilities": {"list": [entry]}, "warnings": {}}
        check = policy["check_report"]
        with redirect_stdout(io.StringIO()):
            self.assertTrue(check(report, policy["DEBT"]["."]))
            self.assertFalse(check(report, policy["DEBT"]["platform/nrf52840"]))
            package["version"] = "0.5.6"
            self.assertFalse(check(report, policy["DEBT"]["."]))
            report["vulnerabilities"]["list"] = []
            report["warnings"]["unsound"] = [entry]
            self.assertFalse(check(report, policy["DEBT"]["."]))
            report["settings"]["ignore"] = ["RUSTSEC-2026-0387"]
            with self.assertRaises(ValueError):
                check(report, set())

    def test_unreviewed_git_revision_fails(self):
        with TemporaryDirectory() as temp:
            lock = Path(temp) / "Cargo.lock"
            lock.write_text('[[package]]\nname="test"\nsource="git+https://github.com/lora-rs/lora-rs#abc"')
            with self.assertRaises(ValueError):
                policy["check_sources"](lock)


if __name__ == "__main__":
    unittest.main()
