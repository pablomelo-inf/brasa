#!/usr/bin/env python3
"""Builds the landing page: python3 site/build.py OUTDIR (make site).

One template in code and one text file (texts.json) with the three languages become three static HTML
pages (PT at the root, EN in en/, ES in es/), plus the stylesheet, the icon, robots.txt, sitemap.xml and
llms.txt. Nothing is rendered by JavaScript: search engines and AI answer engines read the HTML.
SITE_URL is where the site is published (no trailing slash); it defaults to the project's GitHub Pages.
"""

import html
import json
import os
import re
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
FOLDERS = {"pt": "", "en": "en/", "es": "es/"}  # PT is the default: the root
REPO_URL = "https://github.com/pablomelo-inf/brasa"
AI_BOTS = ["GPTBot", "ChatGPT-User", "ClaudeBot", "Claude-Web", "PerplexityBot", "Google-Extended", "CCBot"]


def version() -> str:
    """The released version, read from bin/tm so it is written in one place only."""
    m = re.search(r"^TM_VERSION=(\S+)", (REPO / "bin/tm").read_text(), re.M)
    return m.group(1) if m else "0.0.0"


def apt() -> dict:
    """The APT repository's address and key fingerprint, read from packaging/apt/ where the package takes them
    too, so the page, the README and the package cannot disagree."""
    m = re.search(r"^URIs: (\S+)", (REPO / "packaging/apt/brasa.sources").read_text(), re.M)
    fpr = (REPO / "packaging/apt/fingerprint.txt").read_text().strip()
    if not m or not fpr:
        sys.exit("packaging/apt/ has no address or fingerprint for the APT repository")
    return {"{APT_URL}": m.group(1), "{APT_FPR}": fpr}


def fill(text: str) -> str:
    for key, value in apt().items():
        text = text.replace(key, value)
    return text


def e(text: str) -> str:
    return html.escape(text, quote=True)


def rel(lang: str, target: str) -> str:
    """The relative path from LANG's page to the site's root file TARGET (style.css, favicon.svg)."""
    return ("" if lang == "pt" else "../") + target


def page_url(base: str, lang: str) -> str:
    return f"{base}/{FOLDERS[lang]}"


def switch(base: str, t: dict, lang: str, texts: dict) -> str:
    names = {"pt": "Português", "en": "English", "es": "Español"}
    items = []
    for code in FOLDERS:
        here = ' aria-current="page"' if code == lang else ""
        href = ("./" if code == lang else (("" if lang == "pt" else "../") + FOLDERS[code])) or "./"
        items.append(f'<a href="{href}" hreflang="{code}" lang="{code}"{here}>{names[code]}</a>')
    return f'<nav class="langs" aria-label="{e(t["lang_label"])}">' + " ".join(items) + "</nav>"


def shot(t: dict, lang: str) -> str:
    """The real window, as a picture taken by screenshot.sh in this language."""
    return f"""<figure class="mock">
  <img src="{rel(lang, f"brasa-window-{lang}.png")}" alt="{e(t["shot_alt"])}" width="1100" height="700" loading="lazy">
  <figcaption>{e(t["mock_caption"])}</figcaption>
</figure>"""


def json_ld(base: str, t: dict, lang: str, ver: str) -> str:
    app = {
        "@context": "https://schema.org",
        "@type": "SoftwareApplication",
        "name": "brasa",
        "alternateName": "brasa tmux session manager",
        "description": t["description"],
        "operatingSystem": "Linux",
        "applicationCategory": "DeveloperApplication",
        "softwareVersion": ver,
        "inLanguage": lang,
        "license": "https://www.apache.org/licenses/LICENSE-2.0",
        "url": page_url(base, lang),
        "downloadUrl": f"{REPO_URL}/releases/latest",
        "codeRepository": REPO_URL,
        "screenshot": f"{base}/brasa-window-{lang}.png",
        "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
    }
    faq = {
        "@context": "https://schema.org",
        "@type": "FAQPage",
        "inLanguage": lang,
        "mainEntity": [
            {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in t["faq"]
        ],
    }
    # "</" cannot end the script block early: it is escaped.
    return "\n".join(
        f'<script type="application/ld+json">{json.dumps(d, ensure_ascii=False).replace("</", "<\\/")}</script>'
        for d in (app, faq)
    )


def render(base: str, texts: dict, lang: str, ver: str) -> str:
    t = texts[lang]
    url = page_url(base, lang)
    alternates = "\n".join(
        f'<link rel="alternate" hreflang="{code}" href="{page_url(base, code)}">' for code in FOLDERS
    ) + f'\n<link rel="alternate" hreflang="x-default" href="{page_url(base, "pt")}">'
    features = "".join(f"<li><h3>{e(h)}</h3><p>{e(p)}</p></li>" for h, p in t["features"])
    facts = "".join(f"<li>{e(f)}</li>" for f in t["facts"])
    faq = "".join(f"<details><summary>{e(q)}</summary><p>{e(a)}</p></details>" for q, a in t["faq"])
    nav = t["nav"]
    return f"""<!doctype html>
<html lang="{lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{e(t["title"])}</title>
<meta name="description" content="{e(t["description"])}">
<link rel="canonical" href="{url}">
{alternates}
<meta property="og:type" content="website">
<meta property="og:title" content="{e(t["title"])}">
<meta property="og:description" content="{e(t["description"])}">
<meta property="og:url" content="{url}">
<meta property="og:locale" content="{t["locale"]}">
<meta property="og:site_name" content="brasa">
<meta property="og:image" content="{base}/brasa-og-{lang}.png">
<meta property="og:image:width" content="1100">
<meta property="og:image:height" content="576">
<meta property="og:image:alt" content="{e(t["shot_alt"])}">
<meta name="twitter:card" content="summary_large_image">
<meta name="twitter:image" content="{base}/brasa-og-{lang}.png">
<meta name="theme-color" content="#1A1B1F">
<link rel="icon" href="{rel(lang, "favicon.svg")}" type="image/svg+xml">
<link rel="stylesheet" href="{rel(lang, "style.css")}">
{json_ld(base, t, lang, ver)}
</head>
<body>
<a class="skip" href="#main">{e(t["skip"])}</a>
<header>
  <a class="brand" href="./"><img src="{rel(lang, "favicon.svg")}" alt="brasa" width="32" height="32"><span>brasa</span></a>
  <nav aria-label="menu">
    <a href="#features">{e(nav["features"])}</a>
    <a href="#install">{e(nav["install"])}</a>
    <a href="#faq">{e(nav["faq"])}</a>
    <a href="{REPO_URL}" rel="noopener noreferrer">{e(nav["source"])}</a>
  </nav>
  {switch(base, t, lang, texts)}
</header>
<main id="main">
  <section class="hero">
    <p class="tagline">{e(t["tagline"])}</p>
    <h1>{e(t["h1"])}</h1>
    <p class="lead">{e(t["lead"])}</p>
    <p class="cta">
      <a class="button" href="{REPO_URL}/releases/latest" rel="noopener noreferrer">{e(t["cta_download"])}</a>
      <a class="button ghost" href="#install">{e(t["cta_terminal"])}</a>
    </p>
    <ul class="facts">{facts}</ul>
    {shot(t, lang)}
  </section>
  <section id="features">
    <h2>{e(t["features_h2"])}</h2>
    <ul class="grid">{features}</ul>
  </section>
  <section id="install">
    <h2>{e(t["install_h2"])}</h2>
    <h3>{e(t["install_apt_h3"])}</h3>
    <p>{e(t["install_apt"])}</p>
    <pre><code>{e(fill(t["install_apt_cmd"]))}</code></pre>
    <p>{e(fill(t["install_apt_note"]))}</p>
    <h3>{e(t["install_deb_h3"])}</h3>
    <p>{e(t["install_deb"])}</p>
    <pre><code>{e(t["install_deb_cmd"])}</code></pre>
    <p>{e(t["install_deb_note"])} <a href="{REPO_URL}/releases/latest" rel="noopener noreferrer">{e(t["releases"])}</a></p>
    <h3>{e(t["install_git_h3"])}</h3>
    <p>{e(t["install_git"])}</p>
    <pre><code>{e(t["install_git_cmd"])}</code></pre>
  </section>
  <section id="faq">
    <h2>{e(t["faq_h2"])}</h2>
    {faq}
  </section>
</main>
<footer>
  <p>{e(t["footer"])} <a href="{REPO_URL}" rel="noopener noreferrer">{e(t["source_link"])}</a></p>
</footer>
</body>
</html>
"""


def sitemap(base: str) -> str:
    alt = "".join(
        f'    <xhtml:link rel="alternate" hreflang="{c}" href="{page_url(base, c)}"/>\n' for c in FOLDERS
    ) + f'    <xhtml:link rel="alternate" hreflang="x-default" href="{page_url(base, "pt")}"/>\n'
    urls = "".join(f"  <url>\n    <loc>{page_url(base, c)}</loc>\n{alt}  </url>\n" for c in FOLDERS)
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n'
        f"{urls}</urlset>\n"
    )


def robots(base: str) -> str:
    # robots.txt asks, it does not hide anything: what must stay private is simply not in the site.
    bots = "".join(f"User-agent: {b}\nAllow: /\n\n" for b in AI_BOTS)
    return f"User-agent: *\nAllow: /\nDisallow: /apt/\n\n{bots}Sitemap: {base}/sitemap.xml\n"


def llms(base: str, texts: dict, ver: str) -> str:
    lines = [
        "# brasa",
        "",
        "> brasa is a free, open-source tmux session manager for Linux (version " + ver + ", Apache 2.0).",
        "",
        "brasa keeps terminal sessions alive across reboots and SSH drops (tmux-resurrect and tmux-continuum),",
        "has the `tm` command and an optional window to see, open and manage the sessions.",
        "",
        "## Pages",
        "",
    ]
    for lang in FOLDERS:
        lines.append(f"- [{texts[lang]['title']}]({page_url(base, lang)}): {texts[lang]['llms_summary']}")
    lines += ["", "## Source", "", f"- [GitHub repository]({REPO_URL})", f"- [Releases]({REPO_URL}/releases/latest)", ""]
    return "\n".join(lines)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit("usage: build.py OUTDIR")
    out = Path(sys.argv[1])
    base = os.environ.get("SITE_URL", "https://pablomelo-inf.github.io/brasa").rstrip("/")
    if not re.fullmatch(r"https://[A-Za-z0-9.:/_-]+", base):
        sys.exit("SITE_URL must be an https address")
    texts = json.loads((HERE / "texts.json").read_text())
    ver = version()
    for lang, folder in FOLDERS.items():
        (out / folder).mkdir(parents=True, exist_ok=True)
        (out / folder / "index.html").write_text(render(base, texts, lang, ver))
    shutil.copyfile(HERE / "style.css", out / "style.css")
    shutil.copyfile(HERE / "favicon.svg", out / "favicon.svg")
    for lang in FOLDERS:
        for kind in ("window", "og"):
            shutil.copyfile(HERE / f"brasa-{kind}-{lang}.png", out / f"brasa-{kind}-{lang}.png")
    (out / "sitemap.xml").write_text(sitemap(base))
    (out / "robots.txt").write_text(robots(base))
    (out / "llms.txt").write_text(llms(base, texts, ver))


if __name__ == "__main__":
    main()
