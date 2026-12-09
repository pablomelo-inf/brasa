"""Tests of the landing page build: python3 site/test_site.py (or make site-test).

They build the site into a temporary folder and check what search engines, AI answer engines and
visitors depend on, plus that nothing personal or active ends up in it.
"""

import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path
from xml.etree import ElementTree

HERE = Path(__file__).resolve().parent
BASE = "https://example.test/brasa"
LANGS = {"pt": "", "en": "en/", "es": "es/"}  # language -> folder ("" is the root)


class Page(HTMLParser):
    """Collects what the tests look at from one HTML page."""

    def __init__(self):
        super().__init__()
        self.lang = None
        self.title = ""
        self.h1 = []
        self.h2 = 0
        self.meta = {}
        self.links = []  # (rel, hreflang, href)
        self.anchors = []
        self.images = []
        self.scripts = []  # (type, src)
        self.json_ld = []
        self.tags = set()
        self._in = None
        self._buf = ""

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        self.tags.add(tag)
        if tag == "html":
            self.lang = a.get("lang")
        elif tag == "meta":
            key = a.get("name") or a.get("property")
            if key:
                self.meta[key] = a.get("content", "")
        elif tag == "link":
            self.links.append((a.get("rel"), a.get("hreflang"), a.get("href")))
        elif tag == "a":
            self.anchors.append(a)
        elif tag == "img":
            self.images.append(a)
        elif tag == "script":
            self.scripts.append((a.get("type"), a.get("src")))
        if tag in ("title", "h1", "script"):
            self._in, self._buf = tag, ""
        if tag == "h2":
            self.h2 += 1

    def handle_endtag(self, tag):
        if tag == self._in:
            if tag == "title":
                self.title = self._buf.strip()
            elif tag == "h1":
                self.h1.append(self._buf.strip())
            elif tag == "script" and self.scripts and self.scripts[-1][0] == "application/ld+json":
                self.json_ld.append(json.loads(self._buf))
            self._in = None

    def handle_data(self, data):
        if self._in:
            self._buf += data


class SiteTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.out = Path(cls.tmp.name)
        env = {"SITE_URL": BASE, "PATH": "/usr/bin:/bin"}
        subprocess.run([sys.executable, str(HERE / "build.py"), str(cls.out)], check=True, env=env)
        cls.pages = {}
        for lang, folder in LANGS.items():
            p = Page()
            p.feed((cls.out / folder / "index.html").read_text())
            cls.pages[lang] = p

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def url(self, lang):
        return f"{BASE}/{LANGS[lang]}"

    def test_publishes_only_the_site_files(self):
        files = sorted(str(p.relative_to(self.out)) for p in self.out.rglob("*") if p.is_file())
        self.assertEqual(
            files,
            sorted([
                "index.html", "en/index.html", "es/index.html", "style.css", "favicon.svg",
                "robots.txt", "sitemap.xml", "llms.txt",
                *[f"brasa-window-{lang}.png" for lang in LANGS],
                *[f"brasa-og-{lang}.png" for lang in LANGS],
            ]),
        )

    def test_each_page_has_its_language_title_description_and_one_h1(self):
        titles = set()
        for lang, p in self.pages.items():
            self.assertEqual(p.lang, lang)
            # "brasa" is a common word: it always comes with "tmux" in the title and the description.
            self.assertIn("brasa", p.title.lower(), lang)
            self.assertIn("tmux", p.title.lower(), lang)
            self.assertIn("tmux", p.meta["description"].lower(), lang)
            self.assertLessEqual(len(p.title), 70, lang)
            self.assertLessEqual(len(p.meta["description"]), 170, lang)
            self.assertEqual(len(p.h1), 1, lang)
            self.assertGreaterEqual(p.h2, 3, lang)
            for tag in ("main", "nav", "footer", "header"):
                self.assertIn(tag, p.tags, f"{lang}: <{tag}>")
            titles.add(p.title)
        self.assertEqual(len(titles), 3, "each language has its own title")

    def test_canonical_and_hreflang_point_at_the_three_pages_and_x_default(self):
        for lang, p in self.pages.items():
            canonical = [href for rel, _, href in p.links if rel == "canonical"]
            self.assertEqual(canonical, [self.url(lang)], lang)
            alt = {h: href for rel, h, href in p.links if rel == "alternate" and h}
            self.assertEqual(
                alt,
                {"pt": self.url("pt"), "en": self.url("en"), "es": self.url("es"), "x-default": self.url("pt")},
                lang,
            )

    def test_the_language_switch_is_made_of_plain_links(self):
        for lang, p in self.pages.items():
            hrefs = {a.get("hreflang"): a.get("href") for a in p.anchors if a.get("hreflang")}
            self.assertEqual(set(hrefs), {"pt", "en", "es"}, lang)
            # The page itself is marked, the others are links to the other folders.
            here = [a for a in p.anchors if a.get("hreflang") == lang][0]
            self.assertEqual(here.get("aria-current"), "page", lang)

    def test_open_graph_and_twitter_cards(self):
        for lang, p in self.pages.items():
            self.assertEqual(p.meta["og:title"], p.title)
            self.assertEqual(p.meta["og:url"], self.url(lang))
            self.assertEqual(p.meta["og:type"], "website")
            self.assertEqual(p.meta["og:locale"][:2], lang)
            self.assertEqual(p.meta["twitter:card"], "summary_large_image")
            # The preview picture is an absolute address, the language's own crop of the window.
            image = f"{BASE}/brasa-og-{lang}.png"
            self.assertEqual(p.meta["og:image"], image)
            self.assertEqual(p.meta["twitter:image"], image)
            self.assertTrue(p.meta["og:image:alt"])
            self.assertEqual((p.meta["og:image:width"], p.meta["og:image:height"]), ("1100", "576"))

    def test_the_readme_points_at_the_site_in_its_three_languages(self):
        base = re.search(r'"SITE_URL", "([^"]+)"', (HERE / "build.py").read_text()).group(1).rstrip("/")
        readme = (HERE.parent / "README.md").read_text()
        for url in (f"{base}/", f"{base}/en/", f"{base}/es/"):
            self.assertIn(url, readme)

    def test_the_apt_instructions_use_the_address_and_key_the_package_ships(self):
        root = HERE.parent
        sources = (root / "packaging/apt/brasa.sources").read_text()
        url = re.search(r"^URIs: (\S+)", sources, re.M).group(1)
        fpr = (root / "packaging/apt/fingerprint.txt").read_text().strip()
        self.assertTrue(url.startswith("https://"), "the repository is reached over https")
        for lang, folder in LANGS.items():
            text = (self.out / folder / "index.html").read_text()
            self.assertIn(f"curl -fsSLO {url}/brasa-archive-keyring.gpg", text, lang)
            self.assertIn(f"{url}/brasa.sources | sudo tee /etc/apt/sources.list.d/brasa.sources", text, lang)
            self.assertIn("gpg --show-keys --fingerprint", text, lang)
            self.assertIn(fpr, text, lang)
            self.assertIn("apt install brasa", text, lang)
            self.assertNotIn("{APT_", text, "every placeholder is filled")
            self.assertNotRegex(text, r"apt-key|trusted=yes|trusted\.gpg", lang)
        readme = (root / "README.md").read_text()
        self.assertIn(url, readme)
        self.assertIn(fpr, readme, "the README shows the same fingerprint")

    def test_the_fingerprint_shown_is_the_one_of_the_key_in_the_package(self):
        if not shutil.which("gpg"):
            self.skipTest("gpg is not installed")
        root = HERE.parent
        with tempfile.TemporaryDirectory() as home:
            Path(home).chmod(0o700)
            out = subprocess.run(
                ["gpg", "--batch", "--show-keys", "--with-colons", str(root / "packaging/apt/brasa-archive-keyring.gpg")],
                env={"GNUPGHOME": home, "PATH": "/usr/bin:/bin"}, capture_output=True, text=True, check=True).stdout
        real = next(l.split(":")[9] for l in out.splitlines() if l.startswith("fpr"))
        shown = (root / "packaging/apt/fingerprint.txt").read_text().replace(" ", "").strip()
        self.assertEqual(shown, real)

    def test_the_page_shows_the_real_window_in_its_language(self):
        for lang, p in self.pages.items():
            shots = [i for i in p.images if "brasa-window-" in i.get("src", "")]
            self.assertEqual(len(shots), 1, lang)
            src = shots[0]["src"]
            self.assertTrue(src.endswith(f"brasa-window-{lang}.png"), src)
            self.assertEqual((shots[0]["width"], shots[0]["height"]), ("1100", "700"))
            self.assertTrue(len(shots[0]["alt"]) > 20, "the alt text describes the picture")
            self.assertTrue((self.out / LANGS[lang] / src).resolve().is_file())
            self.assertIn(f"{BASE}/brasa-window-{lang}.png", json.dumps(p.json_ld, ensure_ascii=False))

    def test_structured_data_describes_the_software_and_the_questions(self):
        for lang, p in self.pages.items():
            kinds = {d["@type"]: d for d in p.json_ld}
            self.assertEqual(set(kinds), {"SoftwareApplication", "FAQPage"}, lang)
            app = kinds["SoftwareApplication"]
            self.assertEqual(app["name"], "brasa")
            self.assertEqual(app["operatingSystem"], "Linux")
            self.assertEqual(app["applicationCategory"], "DeveloperApplication")
            self.assertEqual(app["offers"]["price"], "0")
            self.assertTrue(re.fullmatch(r"\d+\.\d+\.\d+", app["softwareVersion"]), app["softwareVersion"])
            self.assertTrue(app["downloadUrl"].startswith("https://github.com/"))
            self.assertIn("apache.org/licenses/LICENSE-2.0", app["license"])
            self.assertEqual(app["inLanguage"], lang)
            faq = kinds["FAQPage"]["mainEntity"]
            self.assertGreaterEqual(len(faq), 4, lang)
            for q in faq:
                self.assertEqual(q["@type"], "Question")
                self.assertTrue(q["name"].endswith("?"), q["name"])
                self.assertGreater(len(q["acceptedAnswer"]["text"]), 40)

    def test_the_questions_in_the_data_are_the_ones_on_the_page(self):
        for lang in LANGS:
            text = (self.out / LANGS[lang] / "index.html").read_text()
            faq = [d for d in self.pages[lang].json_ld if d["@type"] == "FAQPage"][0]
            for q in faq["mainEntity"]:
                self.assertIn(q["name"], text, lang)

    def test_the_first_paragraph_defines_the_product(self):
        for lang, p in self.pages.items():
            text = (self.out / LANGS[lang] / "index.html").read_text()
            m = re.search(r"<h1[^>]*>.*?</h1>\s*<p[^>]*>(.*?)</p>", text, re.S)
            self.assertIsNotNone(m, lang)
            self.assertIn("tmux", m.group(1), lang)
            self.assertIn("brasa", m.group(1), lang)

    def test_nothing_active_or_external_is_loaded(self):
        for lang, p in self.pages.items():
            for typ, src in p.scripts:
                self.assertEqual(typ, "application/ld+json", f"{lang}: only structured data, no script")
                self.assertIsNone(src)
            text = (self.out / LANGS[lang] / "index.html").read_text()
            self.assertNotRegex(text, r"(?i)<(iframe|object|embed|form)\b", lang)
            self.assertNotRegex(text, r"(?i)\son[a-z]+\s*=", f"{lang}: no inline event handlers")
            # Fonts, styles and images come from the site itself.
            for rel, _, href in p.links:
                if rel in ("stylesheet", "icon"):
                    self.assertFalse(href.startswith(("http:", "https:", "//")), href)

    def test_images_have_alt_text_and_external_links_are_safe(self):
        for lang, p in self.pages.items():
            for img in p.images:
                self.assertTrue(img.get("alt"), f"{lang}: {img}")
            for a in p.anchors:
                href = a.get("href", "")
                if href.startswith("http"):
                    self.assertIn("noopener", a.get("rel", ""), f"{lang}: {href}")
                    self.assertTrue(href.startswith("https://"), href)

    def test_internal_links_resolve(self):
        for lang, p in self.pages.items():
            folder = self.out / LANGS[lang]
            for a in p.anchors:
                href = a.get("href", "")
                if href.startswith(("http", "#", "mailto:")):
                    continue
                target = (folder / href).resolve()
                if target.is_dir():
                    target = target / "index.html"
                self.assertTrue(target.exists(), f"{lang}: {href}")
            ids = set(re.findall(r'\sid="([^"]+)"', (folder / "index.html").read_text()))
            for a in p.anchors:
                if a.get("href", "").startswith("#"):
                    self.assertIn(a["href"][1:], ids, f"{lang}: {a['href']}")

    def test_sitemap_lists_the_pages_with_their_alternates(self):
        ns = {"s": "http://www.sitemaps.org/schemas/sitemap/0.9", "x": "http://www.w3.org/1999/xhtml"}
        root = ElementTree.parse(self.out / "sitemap.xml").getroot()
        urls = {u.find("s:loc", ns).text: u for u in root.findall("s:url", ns)}
        self.assertEqual(set(urls), {self.url(lang) for lang in LANGS})
        for loc, u in urls.items():
            alt = {l.get("hreflang"): l.get("href") for l in u.findall("x:link", ns)}
            self.assertEqual(set(alt), {"pt", "en", "es", "x-default"}, loc)

    def test_robots_lets_the_pages_be_read_and_keeps_the_apt_folder_out(self):
        robots = (self.out / "robots.txt").read_text()
        self.assertIn("User-agent: *", robots)
        self.assertIn("Disallow: /apt/", robots)
        self.assertIn(f"Sitemap: {BASE}/sitemap.xml", robots)
        for bot in ("GPTBot", "ClaudeBot", "PerplexityBot", "Google-Extended"):
            self.assertIn(bot, robots)
        self.assertNotRegex(robots, r"(?m)^Disallow:\s*/\s*$", "the pages are not blocked")

    def test_llms_txt_is_a_plain_summary_with_links(self):
        text = (self.out / "llms.txt").read_text()
        self.assertTrue(text.startswith("# brasa"))
        self.assertIn("tmux", text)
        for lang in LANGS:
            self.assertIn(self.url(lang), text)

    def test_the_pictures_carry_no_metadata(self):
        # A PNG's text, EXIF and time chunks can hold a machine's name or a date: none is allowed.
        import struct
        forbidden = {b"tEXt", b"zTXt", b"iTXt", b"eXIf", b"tIME"}
        pictures = sorted(self.out.glob("*.png"))
        self.assertEqual(len(pictures), 6)
        for path in pictures:
            data = path.read_bytes()
            self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n", path.name)
            pos, kinds = 8, set()
            while pos + 8 <= len(data):
                size, kind = struct.unpack(">I4s", data[pos:pos + 8])
                kinds.add(kind)
                pos += 12 + size
            self.assertFalse(kinds & forbidden, f"{path.name}: {kinds & forbidden}")

    def test_nothing_personal_ends_up_in_the_site(self):
        patterns = [r"/home/", r"@gmail\.", r"@hotmail\.", r"claude\.ai/", r"/tmp/claude", r"BEGIN [A-Z ]*PRIVATE KEY"]
        for path in self.out.rglob("*"):
            if path.is_file() and path.suffix != ".png":
                text = path.read_text()
                for pat in patterns:
                    self.assertNotRegex(text, pat, f"{path.name}: {pat}")

    def test_the_stylesheet_respects_reduced_motion_and_dark_text_on_light(self):
        css = (self.out / "style.css").read_text()
        self.assertIn("prefers-reduced-motion", css)
        self.assertIn("prefers-color-scheme", css)
        self.assertNotRegex(css, r"@import|url\(\s*['\"]?https?:", "no external resources")


if __name__ == "__main__":
    unittest.main(verbosity=2)
