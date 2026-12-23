from pathlib import Path
import subprocess
import sys
import tempfile
import shutil
import unittest

class Runner(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "project with spaces"
        for item in ["tools", "prompts"]:
            shutil.copytree(Path(__file__).resolve().parents[1]/item, self.root/item)
        shutil.copyfile(Path(__file__).resolve().parents[1]/"PROGRESS.md", self.root/"PROGRESS.md")

    def cli(self, *args):
        return subprocess.run([sys.executable, "tools/rat.py", *args], cwd=self.root,
                              encoding="utf-8", capture_output=True, timeout=15)

    def test_build_usage(self):
        for args in [(), ("win",), ("ratato", "linux"), ("ratato", "mac", "extra")]:
            result = self.cli("build", *args)
            self.assertEqual(result.returncode, 2)
            self.assertIn("build ratato win", result.stderr)

    def test_summary(self):
        r = self.cli("exec", sys.executable, "-c", "print('a');print('b');print('c');print('d')")
        self.assertEqual(r.returncode, 0)
        self.assertEqual(len(r.stdout.splitlines()), 3)
        self.assertEqual(self.cli("tail", "exec").stdout.splitlines(), ["b","c","d"])

    def test_failure(self):
        r = self.cli("exec", sys.executable, "-c", "raise SystemExit(7)")
        self.assertEqual(r.returncode, 7)
        self.assertEqual(len(r.stdout.splitlines()), 3)
        self.assertIn("FAIL", r.stdout)
        self.assertEqual(self.cli("exec", "ratato_missing_executable_54").returncode, 127)

    def test_route(self):
        path = self.root/"PROGRESS.md"
        data = path.read_text(encoding="utf-8")
        import re
        data = re.sub(r"\| (ACTIVE|DONE|BLOCKED) \|", "| TODO |", data)
        path.write_text(data, encoding="utf-8")
        self.assertIn("prompts/00.md", self.cli("next").stdout)
        path.write_text(data.replace("| TODO |", "| DONE |", 1), encoding="utf-8")
        self.assertIn("prompts/01.md", self.cli("next").stdout)
        self.assertEqual(self.cli("show", "../README").returncode, 2)
        self.assertEqual(self.cli("tail", "../README").returncode, 2)
        self.assertEqual(self.cli("show", "01").returncode, 0)

if __name__ == "__main__":
    unittest.main()
