#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Build the static website in docs/ from the Markdown files. Use only the Python standard library.

Use:
    python3 -I scripts/build-site.py            write the pages
    python3 -I scripts/build-site.py --check    make no change; exit 1 when a page differs from its source

The Markdown files in docs/ and the file CHANGELOG.md are the source of the pages. The Overview page and the page 404 are
in this script. The pages need no build step to be read: they are plain HTML with relative links, and they work from
file:// and from GitHub Pages.
"""

from __future__ import annotations

import html
import posixpath
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
SITE_URL = "https://procurauth.github.io/pupitre/"
REPO_URL = "https://github.com/ProcurAuth/pupitre"
BLOB = REPO_URL + "/blob/main/"
TREE = REPO_URL + "/tree/main/"


def version() -> str:
    """Return the version of the crate."""
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^version = "([^"]+)"', text, re.M)
    if not match:
        raise SystemExit("Cargo.toml has no version")
    return match.group(1)


VERSION = version()

# name of the page, title, short title (navigation), source files (relative to the root), eyebrow, lede, in the navigation
PAGES = [
    ("index.html", "Pupitre", "Overview", None,
     "A web console for one Ansible folder", "", True),
    ("getting-started.html", "Getting started", "Getting started", "docs/GETTING-STARTED.md",
     "A test in ten minutes",
     "Run Pupitre on one machine with the example. Make the keys, change a value in the page, and start the first Check.", True),
    ("configuration.html", "Configuration", "Configuration", "docs/CONFIGURATION.md",
     "One HCL file, a closed schema",
     "The rules of the file, the two profiles and the commands that check it. A mistake stops the start, and the message names the key.", True),
    ("architecture.html", "Architecture", "Architecture", "docs/ARCHITECTURE.md",
     "How the single binary works",
     "The folder, the two profiles, the path of a run, the runner node and the signature of the page.", True),
    ("access.html", "Access and ProcurAuth", "Access", "docs/ACCESS.md",
     "The modes open and authzen",
     "How Pupitre checks the identity token, asks the PDP and applies the decision: the resource tree, the actions, the ceiling and the errors.", False),
    ("security.html", "Security model", "Security", "docs/SECURITY-MODEL.md",
     "What Pupitre protects, and how",
     "The assets, the deployment rules, the controls and the limits that are part of the design. To report a vulnerability, read the security policy.", True),
    ("operations.html", "Operations", "Operations", "docs/OPERATIONS.md",
     "Run it in production",
     "The service, the probes, the logs, the stores, the runner node, the upgrade and the steps to find a problem.", True),
    ("specification.html", "Specification", "Specification", "docs/SPECIFICATION.md",
     "The public specification",
     "The twelve parts of the specification of Pupitre: the overview, the folder and the storage, the access rules, the runs, the API, the configuration, the security, the delivery, the safe subset, the plan, the SSH key in the page, and the page.", False),
    ("reference.html", "Configuration reference", "Reference", "docs/configuration-reference.md",
     "Generated from the code",
     "Each key with its type, its range and its forms. The program makes this page from its table of keys.", True),
    ("changelog.html", "Changelog", "Changelog", "CHANGELOG.md",
     "The changes of each version", "The versions of Pupitre, with the changes and the upgrade steps.", True),
    ("development.html", "Development", "Development", "docs/DEVELOPMENT.md",
     "Build, test and release",
     "The scripts, the checks, the dependencies and the steps of a release.", False),
    ("spec-01.html", "Specification, part 1: Overview", "Part 1", "docs/01-overview.md",
     "Part 1 of the specification", "Purpose, scope, the two storage profiles, architecture, crates, terms and fixed decisions.", False),
    ("spec-02.html", "Specification, part 2: The Ansible folder and the storage", "Part 2", "docs/02-folder-and-storage.md",
     "Part 2 of the specification", "The layout of an Ansible folder, the file classes, the edit of one value and the two storage profiles.", False),
    ("spec-03.html", "Specification, part 3: Access", "Part 3", "docs/03-access.md",
     "Part 3 of the specification", "The two access modes, the resource tree, the actions and the questions of each route.", False),
    ("spec-04.html", "Specification, part 4: Runs", "Part 4", "docs/04-runs.md",
     "Part 4 of the specification", "Check and Apply, the host locks, the command, the sandbox, the SSH broker and the signer.", False),
    ("spec-05.html", "Specification, part 5: API", "Part 5", "docs/05-api.md",
     "Part 5 of the specification", "The listeners, the routes, the bodies and the errors.", False),
    ("spec-06.html", "Specification, part 6: Configuration", "Part 6", "docs/06-configuration.md",
     "Part 6 of the specification", "The file, the blocks, the checks, the contradictions, the command line, the logs and the metrics.", False),
    ("spec-07.html", "Specification, part 7: Security and limits", "Part 7", "docs/07-security-and-limits.md",
     "Part 7 of the specification", "Threats, controls, headers, the limits and what Pupitre does not protect.", False),
    ("spec-08.html", "Specification, part 8: Delivery", "Part 8", "docs/08-delivery.md",
     "Part 8 of the specification", "The build, the tests, the CI, the dependencies and the release.", False),
    ("spec-09.html", "Specification, part 9: The safe subset of Ansible", "Part 9", "docs/09-safe-subset.md",
     "Part 9 of the specification", "The rules that decide which files and tasks a run may use, and the Rules page.", False),
    ("spec-10.html", "Specification, part 10: The plan and the sources of a variable", "Part 10", "docs/10-plan-and-sources.md",
     "Part 10 of the specification", "The variables of a play, their sources, the matrix of the hosts and the problems of a run.", False),
    ("spec-11.html", "Specification, part 11: The SSH key in the page", "Part 11", "docs/11-page-key.md",
     "Part 11 of the specification", "The stored key, the signature in the page, the relay and the checks of the signer.", False),
    ("spec-12.html", "Specification, part 12: The page", "Part 12", "docs/12-page.md",
     "Part 12 of the specification", "The screens, the fields, the popups and the states of the page.", False),
]
PAGE_OF_SOURCE = {p[3]: p[0] for p in PAGES if p[3]}

# The main menu has the same eight entries as the menu of the portal site. A page that is not in the menu marks the
# entry of its section. The footer links the access, specification and development pages. The Specification page links
# its parts.
SECTION = {
    "access.html": "security.html",
    "specification.html": "reference.html",
    "development.html": "operations.html",
}
SECTION.update({f"spec-{n:02d}.html": "reference.html" for n in range(1, 13)})
FAMILY_HOME = "https://procurauth.github.io/"
FAMILY_LINKS = [
    ("Home", FAMILY_HOME),
    ("Specification", "https://procurauth.github.io/procurauth/"),
    ("portal", "https://procurauth.github.io/portal/"),
    ("Stowr", "https://procurauth.github.io/stowr/"),
    ("Hune", "https://procurauth.github.io/hune/"),
]


# ------------------------------------------------------------------ Markdown

def github_slug(heading: str) -> str:
    """Make the anchor that GitHub gives to a Markdown heading."""
    text = re.sub(r"`([^`]*)`", r"\1", heading)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"<[^>]+>", "", text).strip().lower()
    text = re.sub(r"[^\w\- ]", "", text)
    return text.replace(" ", "-")


def map_link(url: str, source_dir: str) -> str:
    """Map the target of a link in a Markdown file to the target in the website."""
    if re.match(r"^[a-z][a-z0-9+.-]*:", url) or url.startswith("//"):
        return url
    if url.startswith("#"):
        return url
    path, _, fragment = url.partition("#")
    target = posixpath.normpath(posixpath.join(source_dir, path))
    suffix = "#" + fragment if fragment else ""
    if target in PAGE_OF_SOURCE:
        return PAGE_OF_SOURCE[target] + suffix
    if target.startswith("docs/") and target.endswith(".html"):
        return target[len("docs/"):] + suffix
    if (ROOT / target).is_dir():
        return TREE + target.rstrip("/") + suffix
    return BLOB + target + suffix


class Inline:
    """Render the inline Markdown of the documents: code, links, images, emphasis."""

    def __init__(self, source_dir: str) -> None:
        self.source_dir = source_dir

    def render(self, text: str) -> str:
        holders: list[str] = []

        def keep_code(match: re.Match[str]) -> str:
            holders.append("<code>" + html.escape(match.group(2), quote=False) + "</code>")
            return f"\x00{len(holders) - 1}\x00"

        text = re.sub(r"(`+)(.+?)\1", keep_code, text)
        text = html.escape(text, quote=False)
        text = re.sub(r"!\[([^\]]*)\]\(([^)\s]+)\)", lambda m: f'<img src="{html.escape(m.group(2))}" alt="{m.group(1)}" loading="lazy">', text)
        text = re.sub(
            r"\[([^\]]+)\]\(([^)\s]+)(?:\s+&quot;[^&]*&quot;)?\)",
            lambda m: f'<a href="{html.escape(map_link(html.unescape(m.group(2)), self.source_dir))}">{m.group(1)}</a>',
            text,
        )
        text = re.sub(r"&lt;(https?://[^\s&]+)&gt;", r'<a href="\1">\1</a>', text)
        text = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", text)
        text = re.sub(r"(?<![\w*])\*(?![\s*])(.+?)(?<![\s*])\*(?![\w*])", r"<em>\1</em>", text)
        return re.sub(r"\x00(\d+)\x00", lambda m: holders[int(m.group(1))], text)


def split_row(line: str) -> list[str]:
    """Split a table row at the pipes that are not in a code span."""
    line = line.strip()
    if line.startswith("|"):
        line = line[1:]
    if line.endswith("|"):
        line = line[:-1]
    cells: list[str] = []
    current = ""
    in_code = False
    for char in line:
        if char == "`":
            in_code = not in_code
        if char == "|" and not in_code:
            cells.append(current.strip())
            current = ""
        else:
            current += char
    cells.append(current.strip())
    return cells


class Markdown:
    """A small Markdown renderer for the documents of this repository."""

    def __init__(self, source_dir: str) -> None:
        self.inline = Inline(source_dir)
        self.headings: list[tuple[int, str, str]] = []
        self.slugs: dict[str, int] = {}
        self.title = ""

    def heading_id(self, text: str) -> str:
        slug = github_slug(text)
        count = self.slugs.get(slug, 0)
        self.slugs[slug] = count + 1
        return slug if count == 0 else f"{slug}-{count}"

    def render(self, text: str) -> str:
        lines = text.split("\n")
        out: list[str] = []
        i = 0
        paragraph: list[str] = []

        def flush() -> None:
            if paragraph:
                out.append("<p>" + self.inline.render(" ".join(s.strip() for s in paragraph)) + "</p>")
                paragraph.clear()

        while i < len(lines):
            line = lines[i]
            stripped = line.strip()
            if not stripped:
                flush()
                i += 1
                continue
            fence = re.match(r"^```(\S*)\s*$", stripped)
            if fence:
                flush()
                language = fence.group(1)
                body: list[str] = []
                i += 1
                while i < len(lines) and not lines[i].strip().startswith("```"):
                    body.append(lines[i])
                    i += 1
                i += 1
                out.append(self.code_block(language, "\n".join(body)))
                continue
            heading = re.match(r"^(#{1,6})\s+(.*?)\s*#*\s*$", line)
            if heading:
                flush()
                level = len(heading.group(1))
                content = heading.group(2)
                if level == 1 and not self.title:
                    self.title = re.sub(r"`", "", content)
                    i += 1
                    continue
                identifier = self.heading_id(content)
                self.headings.append((level, re.sub(r"`", "", content), identifier))
                rendered = self.inline.render(content)
                if level == 2:
                    out.append(f'<h2 id="{identifier}"><a class="self" href="#{identifier}">{rendered}</a></h2>')
                else:
                    out.append(f'<h{level} id="{identifier}">{rendered}</h{level}>')
                i += 1
                continue
            if stripped.startswith("|") and i + 1 < len(lines) and re.match(r"^\s*\|?\s*:?-{3,}", lines[i + 1]):
                flush()
                rows: list[str] = []
                while i < len(lines) and lines[i].strip().startswith("|"):
                    rows.append(lines[i])
                    i += 1
                out.append(self.table(rows))
                continue
            if re.match(r"^\s*([-*]|\d+\.)\s+", line):
                flush()
                block, i = self.list_block(lines, i)
                out.append(block)
                continue
            if re.match(r"^-{3,}$", stripped):
                flush()
                out.append("<hr>")
                i += 1
                continue
            paragraph.append(line)
            i += 1
        flush()
        return "\n".join(out)

    def code_block(self, language: str, body: str) -> str:
        label = language or "text"
        escaped = html.escape(body, quote=False)
        return (
            f'<div class="code-wrap"><span class="label">{html.escape(label)}</span>'
            f'<pre data-copy tabindex="0" aria-label="Code example: {html.escape(label)}"><code>{escaped}</code></pre></div>'
        )

    def table(self, rows: list[str]) -> str:
        head = split_row(rows[0])
        body = [split_row(r) for r in rows[2:]]
        labels = [re.sub(r"<[^>]+>", "", self.inline.render(h)) for h in head]
        parts = ['<div class="tablewrap"><table><thead><tr>']
        for cell in head:
            parts.append(f'<th scope="col">{self.inline.render(cell)}</th>')
        parts.append("</tr></thead><tbody>")
        for cells in body:
            parts.append("<tr>")
            for index, cell in enumerate(cells):
                rendered = self.inline.render(cell)
                if index == 0:
                    parts.append(f'<th scope="row">{rendered}</th>')
                else:
                    label = html.escape(labels[index] if index < len(labels) else "", quote=True)
                    parts.append(f'<td data-label="{label}">{rendered}</td>')
            parts.append("</tr>")
        parts.append("</tbody></table></div>")
        return "".join(parts)

    def list_block(self, lines: list[str], i: int) -> tuple[str, int]:
        marker = re.match(r"^(\s*)([-*]|\d+\.)\s+", lines[i])
        assert marker
        indent = len(marker.group(1))
        ordered = marker.group(2)[0].isdigit()
        tag = "ol" if ordered else "ul"
        items: list[str] = []
        while i < len(lines):
            m = re.match(r"^(\s*)([-*]|\d+\.)\s+(.*)$", lines[i])
            if not m or len(m.group(1)) != indent:
                break
            text_lines = [m.group(3)]
            children: list[str] = []
            i += 1
            while i < len(lines):
                nxt = lines[i]
                if not nxt.strip():
                    # A blank line ends the item unless an indented line continues it.
                    j = i + 1
                    while j < len(lines) and not lines[j].strip():
                        j += 1
                    if j < len(lines) and len(lines[j]) - len(lines[j].lstrip()) > indent and not re.match(r"^\s*([-*]|\d+\.)\s+", lines[j]):
                        i = j
                        text_lines.append("")
                        continue
                    break
                nm = re.match(r"^(\s*)([-*]|\d+\.)\s+", nxt)
                lead = len(nxt) - len(nxt.lstrip())
                if nm and len(nm.group(1)) > indent:
                    block, i = self.list_block(lines, i)
                    children.append(block)
                    continue
                if nm and len(nm.group(1)) <= indent:
                    break
                if lead > indent:
                    text_lines.append(nxt.strip())
                    i += 1
                    continue
                break
            paragraphs: list[list[str]] = [[]]
            for text_line in text_lines:
                if text_line == "":
                    paragraphs.append([])
                else:
                    paragraphs[-1].append(text_line)
            texts = [" ".join(p).strip() for p in paragraphs if p]
            if len(texts) > 1:
                body = "".join("<p>" + self.inline.render(t) + "</p>" for t in texts)
            else:
                body = self.inline.render(texts[0] if texts else "")
            items.append("<li>" + body + "".join(children) + "</li>")
            # a blank line between two items keeps the same list
            j = i
            while j < len(lines) and not lines[j].strip():
                j += 1
            if j < len(lines) and j != i:
                nm2 = re.match(r"^(\s*)([-*]|\d+\.)\s+", lines[j])
                if nm2 and len(nm2.group(1)) == indent:
                    i = j
        return f"<{tag}>" + "".join(items) + f"</{tag}>", i


# ----------------------------------------------------------------- templates

MARK = (
    '<svg class="mark" viewBox="0 0 32 32" aria-hidden="true" focusable="false"><rect width="32" height="32" rx="8" fill="var(--accent)"/>'
    '<path d="M9 7h14l3 9H6z" fill="var(--accent-ink)"/>'
    '<path d="M10.2 10h11.6M9.4 12.8h13.2" stroke="var(--accent)" stroke-width="1.6" stroke-linecap="round"/>'
    '<rect x="14.5" y="16" width="3" height="6" fill="var(--accent-ink)"/><rect x="9" y="22" width="14" height="3" rx="1.5" fill="var(--accent-ink)"/></svg>'
)
GITHUB_ICON = (
    '<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path fill="currentColor" d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"/></svg>'
)
THEME_ICON = (
    '<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><circle cx="12" cy="12" r="8.5" fill="none" stroke="currentColor" stroke-width="2"/>'
    '<path d="M12 3.5a8.5 8.5 0 0 1 0 17z" fill="currentColor"/></svg>'
)
DEFAULT_DESCRIPTION = (
    "Pupitre is a web console for one Ansible folder. A person edits values and starts a Check or an Apply from the page. "
    "The page signs each SSH login. It is one static binary with one HCL file."
)


def head(name: str, title: str, description: str) -> str:
    page_title = "Pupitre: configuration and Ansible runs for services on many hosts" if name == "index.html" else f"{title} | Pupitre"
    canonical = SITE_URL if name == "index.html" else SITE_URL + name
    e = html.escape
    return f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<meta name="description" content="{e(description)}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="Pupitre">
<meta property="og:title" content="{e(page_title)}">
<meta property="og:description" content="{e(description)}">
<meta property="og:url" content="{canonical}">
<meta property="og:image" content="{SITE_URL}assets/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="Pupitre: configuration and Ansible runs for services on many hosts. One static binary.">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:title" content="{e(page_title)}">
<meta name="twitter:description" content="{e(description)}">
<meta name="twitter:image" content="{SITE_URL}assets/og.png">
<meta name="twitter:image:alt" content="Pupitre: configuration and Ansible runs for services on many hosts.">
<link rel="canonical" href="{canonical}">
<title>{e(page_title)}</title>
<link rel="icon" href="assets/favicon.svg" type="image/svg+xml">
<link rel="icon" href="assets/favicon-32.png" sizes="32x32" type="image/png">
<link rel="icon" href="assets/favicon.ico" sizes="16x16 32x32 48x48">
<link rel="apple-touch-icon" href="assets/apple-touch-icon.png">
<link rel="manifest" href="site.webmanifest">
<meta name="theme-color" content="#fafafd" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#0c0e15" media="(prefers-color-scheme: dark)">
<link rel="stylesheet" href="assets/site.css">
<script src="assets/site.js"></script>
</head>
<body>
"""


def header(current: str) -> str:
    section = SECTION.get(current)
    items = []
    for name, _title, short, _src, _eyebrow, _lede, nav in PAGES:
        if not nav:
            continue
        # "page" marks the page itself. "true" marks the menu entry of the section that holds the page.
        aria = ' aria-current="page"' if name == current else ' aria-current="true"' if name == section else ""
        items.append(f'<li><a href="{name}"{aria}>{short}</a></li>')
    items.append(f'<li class="nav-gh"><a href="{REPO_URL}">GitHub</a></li>')
    return f"""<a class="skip" href="#main">Skip to the content</a>
<header class="site-header">
  <div class="wrap bar">
    <a class="brand" href="index.html" aria-label="Pupitre, home page">{MARK}<span>Pupitr<b>e</b></span></a>
    <button class="menu-btn" id="menu-btn" type="button" aria-expanded="false" aria-controls="site-nav">Menu</button>
    <nav id="site-nav" aria-label="Main"><ul>{"".join(items)}</ul></nav>
    <a class="gh-link" href="{REPO_URL}" aria-label="Pupitre on GitHub" title="Pupitre on GitHub">{GITHUB_ICON}<span>GitHub</span></a>
    <button class="icon-btn" id="theme-btn" type="button" aria-label="Switch colour theme" title="Switch colour theme">{THEME_ICON}</button>
  </div>
</header>
<main id="main">
"""


def footer() -> str:
    family = "".join(f'\n          <li><a href="{url}">{label}</a></li>' for label, url in FAMILY_LINKS)
    return f"""</main>
<footer class="site-footer">
  <div class="wrap">
    <div class="foot-grid">
      <div>
        <h2>Learn</h2>
        <ul>
          <li><a href="getting-started.html">Getting started</a></li>
          <li><a href="configuration.html">Configuration</a></li>
          <li><a href="architecture.html">Architecture</a></li>
          <li><a href="specification.html">Specification</a></li>
        </ul>
      </div>
      <div>
        <h2>Run</h2>
        <ul>
          <li><a href="access.html">Access and ProcurAuth</a></li>
          <li><a href="security.html">Security model</a></li>
          <li><a href="operations.html">Operations</a></li>
          <li><a href="reference.html">Configuration reference</a></li>
        </ul>
      </div>
      <div>
        <h2>Project</h2>
        <ul>
          <li><a href="{REPO_URL}">Repository</a></li>
          <li><a href="{REPO_URL}/releases/latest">Downloads</a></li>
          <li><a href="changelog.html">Changelog</a></li>
          <li><a href="development.html">Development</a></li>
        </ul>
      </div>
      <div>
        <h2>ProcurAuth</h2>
        <ul>{family}
        </ul>
      </div>
    </div>
    <div class="foot-legal">
      <p>Pupitre, version {VERSION}. Part of <a href="{FAMILY_HOME}">ProcurAuth</a>.</p>
      <p>Licence: <a href="{BLOB}LICENSE-MIT">MIT</a> or <a href="{BLOB}LICENSE-APACHE">Apache-2.0</a>.</p>
      <p><a href="{BLOB}SECURITY.md">Security policy</a></p>
    </div>
  </div>
</footer>
</body>
</html>
"""


def doc_page(name: str, title: str, eyebrow: str, lede: str, source: str) -> str:
    path = ROOT / source
    text = path.read_text(encoding="utf-8")
    md = Markdown(posixpath.dirname(source))
    body = md.render(text)
    # A page with fewer than three sections lists its sub-sections too (the parts of the specification have one section).
    levels = (2,) if sum(1 for h in md.headings if h[0] == 2) >= 3 else (2, 3)
    toc = "".join(f'<li><a href="#{ident}">{html.escape(label)}</a></li>' for level, label, ident in md.headings if level in levels)
    description = lede
    h1_title = title
    lede_html = f'<p class="lede">{html.escape(lede)}</p>' if lede else ""
    edit = f'<p class="src">This page comes from <a href="{BLOB}{source}"><code>{source}</code></a> in the repository.</p>'
    toc_html = (
        f'<nav class="toc" aria-label="On this page"><details class="toc-details" open><summary>On this page</summary><ol>{toc}</ol></details></nav>'
        if toc else ""
    )
    layout = "wrap doc-layout" if toc else "wrap narrow doc-layout"
    return (
        head(name, title, description)
        + header(name)
        + f'<div class="page-head"><div class="wrap"><p class="eyebrow"><span class="badge">Version {VERSION}</span> {html.escape(eyebrow)}</p>'
        + f"<h1>{html.escape(h1_title)}</h1>{lede_html}</div></div>"
        + f'<div class="{layout}">{toc_html}<article class="doc">{edit}{body}</article></div>\n'
        + footer()
    )


def has_image(src: str) -> bool:
    """Tell if a screenshot exists in docs/assets/img. The site shows a screenshot only when its file exists."""
    return (DOCS / "assets" / "img" / src).is_file()


def figure(src: str, alt: str, caption: str, extra: str = "") -> str:
    return (
        f'<figure class="shot{extra}"><img src="assets/img/{src}" alt="{html.escape(alt)}" loading="lazy" decoding="async">'
        f"<figcaption>{caption}</figcaption></figure>"
    )


def panel(src: str, alt: str, caption: str) -> str:
    return (
        f'<figure class="panel"><img src="assets/{src}" alt="{html.escape(alt)}" loading="lazy" decoding="async">'
        f"<figcaption>{caption}</figcaption></figure>"
    )


QUICKSTART = """curl -fsSLO https://github.com/ProcurAuth/pupitre/releases/download/v%(v)s/pupitre_%(v)s_linux_amd64.tar.gz
curl -fsSLO https://github.com/ProcurAuth/pupitre/releases/download/v%(v)s/SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
tar -xzf pupitre_%(v)s_linux_amd64.tar.gz
pupitre_%(v)s_linux_amd64/pupitre print-reference --format hcl --profile volume"""

# The screenshots of the product, in groups: file, alt text, caption. `tests/page/shots.py` writes the files. A screenshot that has no
# file is left out of the page.
SCREENSHOT_GROUPS = [
    ("Values and runs", [
        ("hero.webp", "The page of a unit: the flow of its operations with its next steps, then its values as a text of HCL", "<strong>The unit page.</strong> The operations as a flow from left to right, the next steps, and the values as a text of HCL."),
        ("environments.webp", "The start page: one card for each environment, with its newest runs", "<strong>Environments.</strong> Each environment that the subject can see, with its newest runs."),
        ("environment.webp", "The page of an environment: each unit with its status, its last operations and its actions, and the latest runs", "<strong>Environment.</strong> The state of each unit, what ran last, and what needs you."),
        ("environment-folds.webp", "The page of an environment with the fold sections Hosts, Common values and Secrets", "<strong>Fold sections.</strong> The hosts, the common values and the secrets open on the page of the environment."),
        ("common.webp", "The common values of an environment as a text of HCL, with the newest version and the open panel Keys", "<strong>Common values.</strong> A text of HCL, its newest version, its history and the panel Keys."),
        ("host.webp", "The drawer of a host: its address, its values, its free variables and the panel Effective", "<strong>Host.</strong> A drawer over the page: the values, the free variables and the panel Effective."),
        ("history.webp", "The history of versions of the values of a unit, with the difference of two texts of HCL", "<strong>History.</strong> Each save is a version. You can compare the texts of two versions."),
        ("check-panel.webp", "The panel Check and apply on the page of a unit: the choice of hosts and a message", "<strong>Start a check.</strong> The person picks the hosts. The apply comes after a passed check."),
        ("run-check.webp", "The record of a check run: the status, one row for each host, the steps of the plan and the output", "<strong>Check run.</strong> The status, one row for each host, the steps of the plan and the output."),
        ("run-plan.webp", "The tab Variables of the plan of a run: each variable with its value, its source and the count of steps", "<strong>Plan.</strong> Each variable of the code, with its value and its source."),
        ("command.webp", "The panel of a command with typed parameters and a confirmation", "<strong>Commands.</strong> A form from the typed parameters, with a confirmation."),
        ("unit-dark.webp", "The page of a unit in the dark theme, with a failed check in its flow", "<strong>Two themes.</strong> The page has a light theme and a dark theme."),
        ("mobile.webp", "The side panel as a drawer at the width of a phone", "<strong>Narrow screens.</strong> The side panel is a drawer. The page has no horizontal scroll at 390 pixels."),
    ]),
    ("Playbooks and roles", [
        ("playbooks.webp", "The playbooks and the roles of an environment, each with its state dot, its kind and its versions", "<strong>Playbooks.</strong> One list for the playbooks and the roles, each with its state."),
        ("playbook-builder.webp", "The page Playbook in the mode builder: the steps, the form of one step and the YAML that Pupitre writes", "<strong>Builder.</strong> A form of steps. Pupitre writes the YAML next to it."),
        ("playbook-downloads.webp", "The downloads of a playbook, with the form of a release asset of GitHub", "<strong>Downloads.</strong> A release asset of GitHub with its SHA-256. A step copies it to the hosts."),
        ("file-editor.webp", "The editor of a file with variables in colour, with the list Variables of the references", "<strong>Files with variables.</strong> The references in colour, and the list of variables with their sources."),
        ("playbook-raw.webp", "The page Playbook in the mode raw: the tree of the files and the YAML text", "<strong>Raw editor.</strong> The files of a playbook as a tree, with the YAML in colour."),
        ("role.webp", "The page Role: the arguments of a role and the playbooks that use it", "<strong>Role.</strong> The arguments of a role, and the playbooks that use it."),
        ("publish.webp", "The drawer Publish, tab Details: the draft, the published version and the message", "<strong>Publish.</strong> The draft, the published version and the message of the publication."),
        ("publish-changes.webp", "The drawer Publish, tab Changes: the difference of each member of the draft", "<strong>Changes.</strong> The difference of each member, before the person publishes."),
        ("import.webp", "The drawer Import: the entries of a folder, each with a dot, a reason and the button Skip", "<strong>Import.</strong> Each entry of a folder has a dot and a reason. A person skips a refused entry."),
    ]),
    ("Variables, secrets and rights", [
        ("freevars-environment.webp", "The common values and the free variables of an environment, each as a text in colour", "<strong>Free variables.</strong> A text in the form of a .env file, under the values of the layer."),
        ("freevars-unit.webp", "The free variables of a unit with the open panel Effective", "<strong>Effective.</strong> The panel shows each variable of the view and the layer that gives it."),
        ("secrets.webp", "The secrets of an environment: the SSH key, the GitHub token, names and fingerprints, never values", "<strong>Secrets.</strong> The page shows a fingerprint, never a value."),
        ("github-token.webp", "The form of the GitHub token with its fixed warning", "<strong>GitHub token.</strong> The form has a fixed warning. A classic token gets a second warning."),
        ("restricted.webp", "The page of an environment for a subject with rights on one unit only", "<strong>Few rights.</strong> The server sends only the items that the subject can see."),
        ("access-refused.webp", "The refusal that the page shows when the PDP says no", "<strong>Refusal.</strong> The PDP refuses an action. The page shows the action."),
    ]),
]
SCREENSHOTS = [item for _, items in SCREENSHOT_GROUPS for item in items]


def overview() -> str:
    name = "index.html"
    description = DEFAULT_DESCRIPTION
    cards = [
        ("M4 6h16M4 12h16M4 18h16", "One Ansible folder",
         "Pupitre reads the folder as it is and adds no format of its own. A value goes to its file when you leave the field.",
         "architecture.html#the-ansible-folder"),
        ("M5 12l5 5L20 6", "Check and Apply",
         "A Check runs Ansible with check and diff. An Apply needs no Check before it. Each run is in a sandbox, on a copy of the files.",
         "architecture.html#the-path-of-a-run"),
        ("M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z", "The page signs",
         "The server holds no private SSH key. The page signs each SSH login. The page must stay open during a run.",
         "architecture.html#the-page-signs"),
    ]
    card_html = "".join(
        f'<a class="card" href="{href}"><div class="ico"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" '
        f'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="{path}"/></svg></div><h3>{title}</h3><p>{text}</p></a>'
        for path, title, text, href in cards
    )
    features = [
        ("Folder", "One Ansible folder as it is: inventories, group_vars, host_vars, playbooks, roles and ansible.cfg. The page edits one value at a time and keeps a version of each file."),
        ("Runs", "A Check or an Apply of one playbook on the selected hosts of one inventory. The two have no order. Host locks stop two Applies on one host."),
        ("Safe subset", "Pupitre refuses files that use forms outside a closed subset of Ansible. A refused file blocks only the pairs that use it."),
        ("SSH", "The page signs each SSH login. The server holds no private key. The broker checks pinned host keys and offers the post-quantum key exchange first."),
        ("Stores", "The profile volume serves a folder with a SQLite file. The profile postgres keeps files and runs in PostgreSQL and serves two instances or more."),
        ("Access", "The mode authzen checks an identity token and asks a PDP. The mode open needs a proxy that signs users in."),
        ("Configuration", "One HCL file with a closed schema. A mistake stops the start. The command print-config shows each value and its source."),
        ("Operation", "JSON logs, Prometheus metrics, an OTLP exporter of traces and a second port for the probes."),
        ("Page", "Plain JavaScript, HTML and CSS with no framework and no build step. No request goes to another origin."),
    ]
    rows = "".join(f'<tr><th scope="row">{a}</th><td data-label="What Pupitre does">{b}</td></tr>' for a, b in features)
    groups = []
    groups = [(title, items) for title, items in groups if items]
    if groups:
        blocks = "".join(
            f'    <h3 class="shots-group">{title}</h3>\n    <div class="shots">' + "".join(figure(*item) for item in items) + "</div>\n"
            for title, items in groups
        )
        shots_section = (
            '<section class="section" aria-labelledby="see-h">\n  <div class="wrap">\n'
            '    <div class="section-head"><h2 id="see-h">See it</h2>\n'
            '    <p>Each picture shows the page of the product with synthetic data. A test server gives the data.</p></div>\n'
            + blocks + "  </div>\n</section>\n"
        )
    else:
        shots_section = ""
    hero_media = ""
    return (
        head(name, "Pupitre", description)
        + header(name)
        + f"""<section class="hero" aria-labelledby="hero-title">
  <div class="wrap hero-grid">
    <div>
      <p class="eyebrow"><span class="badge">Version {VERSION}</span> A web console for one Ansible folder</p>
      <h1 id="hero-title">Pupitre</h1>
      <p class="promise">One Ansible folder, one static binary and one HCL file.</p>
      <p class="sub">Edit the values of your Ansible folder in a page. Start a Check or an Apply of one playbook on chosen hosts. The page signs each SSH login, so the server holds no private key.</p>
      <div class="btn-row">
        <a class="btn primary" href="getting-started.html">Get started</a>
        <a class="btn" href="{REPO_URL}/releases/latest">Download v{VERSION}</a>
      </div>
      <p class="more"><a href="architecture.html">See how it works</a></p>
    </div>
    <div class="hero-shot">{hero_media}</div>
  </div>
</section>
<section class="section" aria-labelledby="why-h">
  <div class="wrap">
    <div class="section-head"><h2 id="why-h">Changes that stay under control</h2>
    <p>Pupitre edits the files of one Ansible folder and starts the runs. It keeps the rules in one place, and it keeps them strict.</p></div>
    <div class="grid c3">{card_html}</div>
  </div>
</section>
<section class="section alt" aria-labelledby="how-h">
  <div class="wrap">
    <div class="section-head"><h2 id="how-h">How it works</h2>
    <p>Pupitre is one static binary. The page is inside. Only the runner node starts Ansible.</p></div>
  </div>
</section>
{shots_section}<section class="section alt" aria-labelledby="features-h">
  <div class="wrap">
    <div class="section-head"><h2 id="features-h">What Pupitre does</h2></div>
    <div class="tablewrap"><table class="feature-table"><thead><tr><th scope="col">Area</th><th scope="col">What Pupitre does</th></tr></thead><tbody>{rows}</tbody></table></div>
  </div>
</section>
<section class="section" aria-labelledby="run-h">
  <div class="wrap narrow">
    <div class="section-head"><h2 id="run-h">Try it in ten minutes</h2>
    <p>Download the archive and check it. The <a href="getting-started.html">guide</a> has each step, with an example folder.</p></div>
    <div class="code-wrap"><span class="label">sh</span><pre data-copy tabindex="0" aria-label="Code example: quick start"><code>{html.escape(QUICKSTART % {"v": VERSION}, quote=False)}</code></pre></div>
    <div class="btn-row"><a class="btn primary" href="getting-started.html">Open the guide</a><a class="btn" href="configuration.html">Read the configuration</a></div>
  </div>
</section>
<section class="section alt" aria-labelledby="family-h">
  <div class="wrap narrow">
    <div class="section-head"><h2 id="family-h">The ProcurAuth family</h2>
    <p>Pupitre is a program of the <a href="https://github.com/ProcurAuth">ProcurAuth</a> organisation. The organisation holds the open specification and the programs that follow it. The <a href="https://procurauth.github.io/procurauth/implementations.html">implementations page</a> lists them, with the results of the conformance runs.</p></div>
  </div>
</section>
<section class="section" aria-labelledby="go-h">
  <div class="wrap">
    <div class="section-head"><h2 id="go-h">Where to go next</h2></div>
    <div class="btn-row">
      <a class="btn primary" href="getting-started.html">Getting started</a>
      <a class="btn" href="configuration.html">Configuration</a>
      <a class="btn" href="access.html">Access and ProcurAuth</a>
      <a class="btn" href="specification.html">Specification</a>
      <a class="btn" href="changelog.html">Changelog</a>
    </div>
  </div>
</section>
"""
        + footer()
    )


def not_found() -> str:
    name = "404.html"
    description = "The address does not match a page of this site. Go to the home page of Pupitre or to the guide."
    page = head(name, "Page not found", description)
    # The page 404 can be served at any depth: it loads its files from the public address.
    page = page.replace('<meta name="color-scheme"', '<meta name="robots" content="noindex">\n<meta name="color-scheme"', 1)
    page = page.replace('<link rel="canonical" href="' + SITE_URL + '404.html">\n', "")
    page = page.replace(f'<meta property="og:url" content="{SITE_URL}404.html">\n', "")
    for rel in ("assets/favicon.svg", "assets/favicon-32.png", "assets/favicon.ico", "assets/apple-touch-icon.png", "assets/site.css", "assets/site.js", "site.webmanifest"):
        page = page.replace(f'"{rel}"', f'"{SITE_URL}{rel}"')
    body = header(name)
    body = body.replace('href="index.html"', f'href="{SITE_URL}index.html"')
    body = re.sub(r'<a href="([a-z-]+\.html)"', lambda m: f'<a href="{SITE_URL}{m.group(1)}"', body)
    main = (
        # The rule .page-404 sets the vertical padding. The inner .wrap keeps the side gutter on a narrow screen.
        '<div class="page-404"><div class="wrap narrow"><p class="eyebrow"><span class="badge">Error 404</span></p><h1>Page not found</h1>'
        '<p class="lede">The address does not match a page of this site.</p>'
        f'<div class="btn-row"><a class="btn primary" href="{SITE_URL}index.html">Go to the Pupitre home page</a>'
        f'<a class="btn" href="{SITE_URL}getting-started.html">Getting started</a>'
        f'<a class="btn" href="{FAMILY_HOME}">ProcurAuth home</a></div></div></div>\n'
    )
    foot = footer()
    foot = re.sub(r'href="([a-z-]+\.html)"', lambda m: f'href="{SITE_URL}{m.group(1)}"', foot)
    return page + body + main + foot


def image_size(path: Path) -> tuple[int, int] | None:
    """Return the intrinsic width and height of a PNG, WebP, JPEG, GIF or SVG file, or None."""
    try:
        data = path.read_bytes()
    except OSError:
        return None
    if data[:8] == b"\x89PNG\r\n\x1a\n" and data[12:16] == b"IHDR":
        return int.from_bytes(data[16:20], "big"), int.from_bytes(data[20:24], "big")
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        kind = data[12:16]
        if kind == b"VP8X":
            return 1 + int.from_bytes(data[24:27], "little"), 1 + int.from_bytes(data[27:30], "little")
        if kind == b"VP8 ":
            return int.from_bytes(data[26:28], "little") & 0x3FFF, int.from_bytes(data[28:30], "little") & 0x3FFF
        if kind == b"VP8L":
            bits = int.from_bytes(data[21:25], "little")
            return (bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1
        return None
    if data[:6] in (b"GIF87a", b"GIF89a"):
        return int.from_bytes(data[6:8], "little"), int.from_bytes(data[8:10], "little")
    if data[:2] == b"\xff\xd8":
        i = 2
        while i + 9 < len(data) and data[i] == 0xFF:
            marker = data[i + 1]
            length = int.from_bytes(data[i + 2:i + 4], "big")
            if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC):
                return int.from_bytes(data[i + 7:i + 9], "big"), int.from_bytes(data[i + 5:i + 7], "big")
            i += 2 + length
        return None
    if path.suffix == ".svg":
        root = re.search(r"<svg\b[^>]*>", data.decode("utf-8", "replace"), re.S)
        if not root:
            return None
        tag = root.group(0)
        width = re.search(r'\swidth="([\d.]+)(?:px)?"', tag)
        height = re.search(r'\sheight="([\d.]+)(?:px)?"', tag)
        if width and height:
            return round(float(width.group(1))), round(float(height.group(1)))
        box = re.search(r'\sviewBox="\s*[-\d.]+[\s,]+[-\d.]+[\s,]+([\d.]+)[\s,]+([\d.]+)\s*"', tag)
        if box:
            return round(float(box.group(1))), round(float(box.group(2)))
    return None


def size_images(name: str, page: str) -> str:
    """Write the intrinsic width and height on each local image, so that the layout does not move while it loads.

    The browser loads the image in the hero first, with a high priority. It loads each other image only when the image is
    near the visible part of the page. A local image without a known size stops the build. A local image must have an
    address relative to the page: an address that starts with "/" stops the build. The build ignores a query and a
    fragment in the address.
    """
    hero = re.search(r'<section class="hero".*?</section>', page, re.S)
    hero_span = hero.span() if hero else (0, 0)

    def fix(match: re.Match[str]) -> str:
        tag = match.group(0)
        src = re.search(r'\ssrc="([^"]+)"', tag)
        if src and " width=" not in tag and not re.match(r"^([a-z][a-z0-9+.-]*:|//)", src.group(1)):
            address = html.unescape(src.group(1))
            if address.startswith("/"):
                raise SystemExit(f"site: {name}: the image {src.group(1)} must have an address relative to the page")
            target = DOCS / re.split(r"[?#]", address, maxsplit=1)[0]
            size = image_size(target)
            if size is None:
                raise SystemExit(f"site: {name}: the size of the image {src.group(1)} is unknown")
            tag = tag.replace(src.group(0), f'{src.group(0)} width="{size[0]}" height="{size[1]}"', 1)
        tag = re.sub(r'\s(loading|fetchpriority)="[^"]*"', "", tag)[:-1].rstrip(" /")
        if hero_span[0] <= match.start() < hero_span[1]:
            return tag + ' loading="eager" fetchpriority="high">'
        return tag + ' loading="lazy">'

    return re.sub(r"<img\b[^>]*>", fix, page)


def small_files() -> dict[str, str]:
    urls = [SITE_URL] + [SITE_URL + p[0] for p in PAGES if p[0] not in ("index.html",)]
    sitemap = '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
    sitemap += "".join(f"  <url><loc>{u}</loc></url>\n" for u in urls) + "</urlset>\n"
    manifest = """{
  "name": "Pupitre",
  "short_name": "Pupitre",
  "description": "A web console for the configuration of services and Ansible runs.",
  "start_url": "index.html",
  "scope": "./",
  "display": "browser",
  "background_color": "#fafafd",
  "theme_color": "#4338ca",
  "icons": [
    { "src": "assets/icon-192.png", "sizes": "192x192", "type": "image/png" },
    { "src": "assets/icon-512.png", "sizes": "512x512", "type": "image/png" }
  ]
}
"""
    robots = f"User-agent: *\nAllow: /\n\nSitemap: {SITE_URL}sitemap.xml\n"
    return {"sitemap.xml": sitemap, "site.webmanifest": manifest, "robots.txt": robots}


def build() -> dict[str, str]:
    out: dict[str, str] = {}
    for name, title, _short, source, eyebrow, lede, _nav in PAGES:
        page = overview() if name == "index.html" else doc_page(name, title, eyebrow, lede, source)
        out[name] = size_images(name, page)
    out["404.html"] = size_images("404.html", not_found())
    out.update(small_files())
    return out


def main(argv: list[str]) -> int:
    check = "--check" in argv
    pages = build()
    stale: list[str] = []
    for name, text in sorted(pages.items()):
        path = DOCS / name
        current = path.read_text(encoding="utf-8") if path.exists() else None
        if current != text:
            stale.append(name)
            if not check:
                path.write_text(text, encoding="utf-8")
    if check:
        if stale:
            sys.stdout.write("site: these pages differ from their source: " + ", ".join(stale) + "\nRun: python3 -I scripts/build-site.py\n")
            return 1
        sys.stdout.write(f"site: {len(pages)} files are current\n")
        return 0
    sys.stdout.write(f"site: wrote {len(stale)} of {len(pages)} files\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
