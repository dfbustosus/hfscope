"""Check the project's five documentation entry points. Run from the repo root."""

from html.parser import HTMLParser
from pathlib import Path
import re
import sys
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET


PAGES = ("README.md", "CONTRIBUTING.md", "TDD.md", "docs/cli.md", "docs/index.html")
# Consume images first so [![alt][image]][page] becomes [image][page].
LABEL = r"\[([^\[\]]*)\]"
TAIL = r"(?:\(([^()]*)\)|" + LABEL + r")?"
IMAGE, LINK = (re.compile(prefix + LABEL + TAIL) for prefix in ("!", ""))
HTML_SPACE = " \t\n\r\f"
SRCSET = re.compile(r'''([^\s,'"<>]+)'''  # plain URL, no literal comma or quotes
                    r"(?:[ \t\n\r\f]+([1-9][0-9]*w|(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)x))?")


def srcset_urls(value):
    candidates = value.split(",")
    for i, candidate in enumerate(candidates):
        m = SRCSET.fullmatch(candidate.strip(HTML_SPACE))
        if not m or (m[2] and not re.search(r"[1-9]", m[2])):
            raise ValueError(f"unsupported srcset candidate {candidate.strip()!r}: "
                             "expected URL with optional positive width (520w) or density (2x)")
        # Without a descriptor or whitespace, a browser can read the comma as URL data.
        if (not m[2] and i + 1 < len(candidates) and candidate[-1] not in HTML_SPACE
                and candidates[i + 1][:1] not in HTML_SPACE):
            raise ValueError("ambiguous srcset comma: separate bare URLs with comma-space "
                             "or encode a literal comma as %2C")
        yield m[1]


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        self.links = []
        self.errors = []
        self.anchor = None
        self.text_links = set()
        self.decorations = []

    def handle_data(self, data):
        if self.anchor and data.strip():
            self.text_links.add(self.anchor)

    def handle_endtag(self, tag):
        if tag == "a":
            self.anchor = None

    def close(self):
        super().close()
        for n, anchor in self.decorations:
            if anchor not in self.text_links:
                self.errors.append((n, "image-only link needs nonempty alt text"))

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        n = self.getpos()[0]
        if "id" in attrs:
            self.ids.add(attrs["id"])
        if tag == "a" and "href" in attrs:
            self.anchor = self.getpos()
        if tag == "img":
            if attrs.get("alt") == "" and self.anchor:
                self.decorations.append((n, self.anchor))  # e.g. a mark beside a text label
            elif not (attrs.get("alt") or "").strip():
                self.errors.append((n, "image needs nonempty alt text"))
            if "src" not in attrs:
                self.errors.append((n, "image needs a src"))
        if tag == "base" and "href" in attrs:
            self.errors.append((n, "base href is unsupported; use page-relative URLs"))
        for key in ("href", "src"):
            if key in attrs:
                self.links.append((n, attrs[key] or ""))
        if "srcset" in attrs:
            try:
                self.links.extend((n, url) for url in srcset_urls(attrs["srcset"] or ""))
            except ValueError as exc:
                self.errors.append((n, str(exc)))

    def markdown(self, text):
        definitions, references = set(), []
        html = []
        fence = ""
        for n, line in enumerate(text.splitlines(), 1):
            html.append("")  # Preserve line numbers for embedded HTML.
            if fence:
                if line.strip().startswith(fence) and not line.strip().strip(fence[0]):
                    fence = ""
                continue
            if m := re.match(r"^ {0,3}(`{3,}|~{3,})", line):
                fence = m[1]
                continue
            if m := re.match(r"^ {0,3}#{1,6}\s+(.+)", line):
                title = re.sub(r"\s+#+$", "", m[1].strip()).lower()
                base = re.sub(r"[^\w -]", "", title).replace(" ", "-")
                slug, i = base, 0
                while slug in self.ids:
                    i += 1
                    slug = f"{base}-{i}"
                self.ids.add(slug)
            line = re.sub(r"(`+).*?\1", "code", line)
            if m := re.fullmatch(r" {0,3}\[([^\[\]]+)\]:\s*(.*)", line):
                definitions.add(m[1].casefold())
                self.links.append((n, m[2].strip()))
                continue
            html[-1] = line

            def replace(m):
                label, url, ref = m.groups()
                image = m.re is IMAGE
                if image and not label.strip():
                    self.errors.append((n, "image needs nonempty alt text"))
                if url is not None:
                    self.links.append((n, url))
                elif ref is not None or image:
                    references.append((n, (ref or label).casefold()))
                if url is None and ref is None and m.string.startswith(("(", "["), m.end()):
                    self.errors.append((n, "malformed Markdown link destination or reference"))
                return "image" if image else "link"

            rest = LINK.sub(replace, IMAGE.sub(replace, line))
            if "![" in rest or "](" in rest:
                self.errors.append((n, "malformed or unsupported Markdown link/image"))
        for n, label in references:
            if label not in definitions:
                self.errors.append((n, f"undefined reference [{label}]"))
        self.feed("\n".join(html))


def check_target(source, raw, pages, root):
    if not raw or re.search(r"[\s\\\x00-\x1f]", raw):
        raise ValueError("expected one URL without spaces or backslashes")
    url = urlsplit(raw)
    if url.scheme in ("http", "https", "mailto") or (not url.scheme and url.netloc):
        return  # External destinations are intentionally never fetched or resolved.
    if url.scheme or raw.startswith("/"):
        raise ValueError("use a relative URL, not a scheme or root-relative path")
    if re.search(r"%(?![a-fA-F0-9]{2})", raw):
        raise ValueError("malformed percent escape")
    path = unquote(url.path, errors="strict")
    if path.startswith("/") or path.endswith(("/", "/.", "/..")):
        raise ValueError("expected a relative file target")
    boundary = root
    if source.suffix == ".html":
        boundary = root / "docs"
        if ".." in Path(path).parts:
            raise ValueError("use a child path from the published guide")
    target = ((source.parent / path) if path else source).resolve()
    if not target.is_relative_to(boundary):
        raise ValueError("target escapes the documentation site or checkout")
    if not target.is_file():
        raise ValueError("target is not a file")
    if target.suffix.lower() == ".svg":
        if ET.parse(target).getroot().tag != "{http://www.w3.org/2000/svg}svg":
            raise ValueError("expected an SVG document")
    if url.fragment:
        if target not in pages:
            raise ValueError("fragment target is outside the checked pages")
        if unquote(url.fragment, errors="strict") not in pages[target].ids:
            raise ValueError("fragment not found")


def main():
    root = Path.cwd()
    pages = {root / name: Page() for name in PAGES}
    for path, page in pages.items():
        try:
            text = path.read_text(encoding="utf-8")
            if path.suffix == ".md":
                page.markdown(text)
            else:
                page.feed(text)
            page.close()
        except (OSError, ValueError) as exc:
            page.errors.append((1, str(exc)))
    for path, page in pages.items():
        for n, raw in page.links:
            try:
                check_target(path, raw, pages, root)
            except (OSError, ValueError, RuntimeError, LookupError, ET.ParseError) as exc:
                page.errors.append((n, f"{raw!r}: {exc}"))
        for n, error in sorted(page.errors):
            print(f"{path.relative_to(root)}:{n}: {error}", file=sys.stderr)
    if any(page.errors for page in pages.values()):
        return 1
    print(f"Checked local references on {len(pages)} pages (external URLs skipped).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
