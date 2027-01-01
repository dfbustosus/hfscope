"""Exercise the offline checker as CI runs it, against a temporary checkout."""

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("check_docs.py").resolve()


class DocsCheck(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        (self.root / "docs").mkdir()
        for name in ("CONTRIBUTING.md", "TDD.md", "docs/cli.md"):
            self.write(name, "# CLI: getting started\n")
        self.write("docs/index.html", '<a id="guide" href="#guide">Guide</a>')
        self.write("docs/badge.svg", '<svg xmlns="http://www.w3.org/2000/svg"/>')

    def write(self, path, text):
        (self.root / path).write_text(text, encoding="utf-8")

    def check(self, readme):
        self.write("README.md", readme)
        return subprocess.run([sys.executable, "-B", SCRIPT], cwd=self.root,
                              capture_output=True, text=True, check=False)

    def test_linked_badges_and_fragments(self):
        result = self.check("""[![Guide](docs/badge.svg)](docs/index.html#guide)
[![CLI][badge]][manual]
[badge]: docs/badge.svg
[manual]: docs/cli.md#cli-getting-started
![External](https://never-resolve.invalid/image.svg)
`[example](missing)`
```md
![another example](missing)
```
""")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_bad_references(self):
        for source, diagnostic in (
            ("[![x](absent.svg)](TDD.md)", "absent.svg"),
            ("[![x](docs/badge.svg)](absent.md)", "absent.md"),
            ("[![ ][badge]][page]\n[badge]: docs/badge.svg\n[page]: TDD.md", "alt"),
            ("[![x][badge]][missing]\n[badge]: docs/badge.svg", "missing"),
            ("[x](docs/index.html#absent)", "#absent"),
            ("[x](docs/cli.md#absent)", "#absent"),
            ("[bad](#absent)", "#absent"),
            ("[bad](/docs/cli.md)", "/docs/cli.md"),
            ("[bad](docs/cli.md/)", "docs/cli.md/"),
            ("[bad](TDD.md%00)", "%00"),
            ("[bad](TDD.md", "malformed"),
        ):
            with self.subTest(source=source):
                result = self.check(source)
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn("README.md:1:", result.stderr)
                self.assertIn(diagnostic, result.stderr)

    def test_guide_cannot_leave_the_published_subpath(self):
        # Works in a checkout, breaks when docs/ is mounted at /hfscope/.
        self.write("docs/index.html", '<a href="../docs/cli.md">CLI</a>')
        result = self.check("")
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("../docs/cli.md", result.stderr)

    def test_html_and_svg_errors(self):
        self.write("docs/index.html", '<img src="missing.png"><img alt="badge" src="badge.svg">')
        self.write("docs/badge.svg", "<svg>")
        result = self.check("")
        self.assertEqual(result.returncode, 1, result.stderr)
        for diagnostic in ("docs/index.html:1:", "alt", "missing.png", "badge.svg"):
            self.assertIn(diagnostic, result.stderr)

    def test_srcset_checks_every_candidate_despite_valid_fallback(self):
        self.write("docs/index.html", '<img alt="badge" src="badge.svg" '
                   'srcset="badge.svg 320w, missing.svg 520w">')
        result = self.check("")
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("docs/index.html:1:", result.stderr)
        self.assertIn("missing.svg", result.stderr)

    def test_simple_srcsets(self):
        self.write("docs/index.html", '<picture><source srcset="badge.svg 320w,badge.svg 520w">'
                   '<img alt="badge" src="badge.svg" srcset="badge.svg, badge.svg 1.5x, '
                   'https://never-resolve.invalid/large.svg 2x"></picture>')
        result = self.check("")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_unsupported_srcset(self):
        for value in ("badge.svg 2x 520w", "badge.svg 0w", "badge.svg 0.0x", "badge.svg 1h",
                      "badge.svg,badge.svg 2x", "badge.svg,", ""):
            with self.subTest(srcset=value):
                self.write("docs/index.html", f'<img alt="badge" src="badge.svg" srcset="{value}">')
                result = self.check("")
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertIn("srcset", result.stderr)

    def test_decorative_mark_in_text_link(self):
        for alt, text, status in (('alt=""', 'hfscope', 0), ('alt=""', '', 1), ('', 'hfscope', 1)):
            with self.subTest(alt=alt, text=text):
                self.write("docs/index.html", f'<a href="cli.md"><img src="badge.svg" {alt}>{text}</a>')
                result = self.check("")
                self.assertEqual(result.returncode, status, result.stderr)
                if status:
                    self.assertIn("alt", result.stderr)


if __name__ == "__main__":
    unittest.main()
