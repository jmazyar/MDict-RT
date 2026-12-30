"""Takes the README screenshots of the app page (src/) in Chromium.

The page runs with a stand-in for the Tauri backend and three small sample dictionaries,
written for these pictures. Usage: python screenshots.py OUTPUT_FOLDER
"""
import json
import sys
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

from playwright.sync_api import sync_playwright

from support import ROOT, Quiet, serve, serve_folder

FRAME = (ROOT / "src-tauri/src/entry-frame.html").read_text()
ANDROID = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36"

DICTIONARIES = [
    {"id": 0, "title": "Sample English Dictionary", "file": "English/Sample English.mdx", "entries": 48210, "resource_files": 1},
    {"id": 1, "title": "Sample Thesaurus", "file": "Thesaurus/Sample Thesaurus.mdx", "entries": 12034, "resource_files": 0},
    {"id": 2, "title": "Sample Word Origins", "file": "English/Sample Word Origins.mdx", "entries": 9120, "resource_files": 0},
    {"id": 3, "title": "Sample Idioms", "file": "Idioms/Sample Idioms.mdx", "entries": 6480, "resource_files": 0},
]

WORDS = sorted("""race radio rain raise range rapid rare rate reach read ready real reason
sea seal search season seat second secret section secure see seed seek seem segment seldom
select self sell semester send senior sense sensible sentence separate sequence serenade
serendipitous serendipity serene serenity series serious sermon servant serve service session
set settle seven several severe sew shade shadow shake shall shallow shape share sharp""".split())

STYLE = """<style>
body { font: 16px/1.55 Georgia, "Noto Serif", serif; color: #1f2937; padding: 4px 6px; }
.hw { font: 600 22px system-ui, sans-serif; } .pron { color: #64748b; margin-left: 8px; }
.pos { display: inline-block; margin: 10px 0 2px; font: italic 600 14px system-ui, sans-serif; color: #2563eb; }
ol { margin: 4px 0; padding-left: 22px; } li { margin: 4px 0; }
.ex { color: #475569; font-style: italic; } .syn { color: #0f766e; }
h4 { margin: 12px 0 4px; font: 600 13px system-ui, sans-serif; letter-spacing: .05em; text-transform: uppercase; color: #64748b; }
</style>"""

ENTRIES = {
    (0, "serendipity"): """<div><span class=hw>ser·en·dip·i·ty</span><span class=pron>/ˌsɛr.ənˈdɪp.ɪ.ti/</span></div>
<span class=pos>noun</span>
<ol><li>The happy knack of finding pleasant or useful things without looking for them.
<div class=ex>Meeting her old teacher on the train was pure serendipity.</div></li>
<li>A discovery of this kind.<div class=ex>The museum's best painting was a serendipity found in an attic.</div></li></ol>
<h4>Related</h4><a href="entry://serendipitous">serendipitous</a> (adjective)""",
    (1, "serendipity"): """<span class=pos>noun</span>
<ol><li><span class=syn>chance, luck, good fortune, happy accident, fluke, coincidence</span></li></ol>
<h4>Opposite</h4><span class=syn>misfortune, bad luck</span>""",
    (2, "serendipity"): """<p>Coined in 1754 by the writer Horace Walpole, after <i>The Three Princes of Serendip</i>,
a tale whose heroes were always discovering, by chance, things they were not seeking.
Serendip is an old name for Sri Lanka.</p>""",
    (3, "serendipity"): """<p><b>by serendipity</b> — by a lucky chance.
<div class=ex>We found the café by serendipity, looking for somewhere to shelter from the rain.</div></p>""",
}


def entry(dict_id, word):
    html = ENTRIES.get((dict_id, word))
    if html is None:
        html = f"<div><span class=hw>{word}</span></div><span class=pos>noun</span><ol><li>A sample definition of “{word}”.</li></ol>"
    return FRAME + STYLE + html + "</body></html>"


class Entries(Quiet):
    """Serves /<dictionary id>/?entry=<word> as the real entry frame."""
    def do_GET(self):
        url = urlsplit(self.path)
        dict_id = int(unquote(url.path).strip("/").split("/")[0] or 0)
        word = parse_qs(url.query).get("entry", [""])[0]
        body = entry(dict_id, word).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)


BACKEND = """(() => {
  const options = %s;
  const words = options.words;
  const library = { errors: [], dictionary_order: [], dictionaries: options.dictionaries };
  const commands = {
    is_mobile_app: () => options.mobile,
    build_date: () => "2026-01-15",
    get_appearance: () => ({ dark: options.dark, text_size: 15, show_filenames: false, tap_lookup: false }),
    saved_folder: () => "/home/user/Dictionaries",
    saved_files: () => [],
    open_folder: () => structuredClone(library),
    suggest_words: ({ prefix, limit }) => words.filter(word => word.startsWith(prefix.toLowerCase())).slice(0, limit),
    browse_words: ({ from, forward, limit }) => {
      const at = words.indexOf(from.toLowerCase());
      if (at < 0) return [];
      return forward ? words.slice(at + 1, at + 1 + limit) : words.slice(Math.max(0, at - limit), at);
    },
    index_groups: ({ prefix }) => {
      const counts = new Map();
      for (const word of words.filter(word => word.startsWith(prefix))) {
        const group = word.slice(0, prefix.length + 1);
        counts.set(group, (counts.get(group) ?? 0) + 1);
      }
      return [...counts].sort(([a], [b]) => a < b ? -1 : 1);
    },
    similar_words: () => [],
    lookup_word: ({ word }) => words.includes(word.toLowerCase()) ? options.dictionaries.map(({ id }) => ({ dict_id: id })) : [],
    external_word: () => null,
    focus_startup_lookup: () => true,
    selection_changed: () => null,
    save_preferences: () => null,
  };
  window.__TAURI__ = { core: {
    convertFileSrc: () => options.entries,
    invoke: async (command, args) => command in commands ? commands[command](args || {}) : [],
  } };
})()"""


def main():
    output = Path(sys.argv[1] if len(sys.argv) > 1 else "screenshots")
    output.mkdir(parents=True, exist_ok=True)
    app = serve_folder(ROOT / "src", 8501)
    entries = serve(Entries, 8502)

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch()

        def open_page(mobile=False, dark=False):
            size = {"width": 390, "height": 844} if mobile else {"width": 1280, "height": 800}
            page = browser.new_page(viewport=size, device_scale_factor=2 if mobile else 1,
                                    user_agent=ANDROID if mobile else None)
            options = {"mobile": mobile, "dark": dark, "entries": entries, "words": WORDS,
                       "dictionaries": DICTIONARIES}
            page.add_init_script(BACKEND % json.dumps(options))
            # Printed for the log; a JavaScript error does not stop the screenshots.
            page.on("pageerror", lambda error: print("page error:", error))
            page.goto(app + "index.html")
            page.wait_for_timeout(800)
            return page

        def show_word(page, prefix="seren", word="serendipity"):
            page.fill("#dict-query", prefix)
            page.wait_for_timeout(600)
            page.locator(".word").filter(has_text=word).first.click()
            page.wait_for_timeout(1200)

        def save(page, name):
            page.screenshot(path=str(output / name))
            print("saved", output / name)

        for dark, name in [(False, "desktop.png"), (True, "desktop-dark.png")]:
            page = open_page(dark=dark)
            show_word(page)
            page.click("#expand-dictionaries")
            page.wait_for_timeout(1200)
            save(page, name)
            if not dark:
                page.click("#open-settings")
                page.wait_for_timeout(400)
                # Looking up, with a dictionary chosen to open first, and the one opened last.
                page.select_option("#settings-open-first", index=2)
                page.check("#settings-open-last")
                page.locator("#settings-lookup").evaluate("heading => heading.scrollIntoView({ block: 'start' })")
                page.wait_for_timeout(200)
                save(page, "settings-lookup.png")
                # The order list, which shows the folders.
                page.locator("#dictionary-order-settings").scroll_into_view_if_needed()
                page.wait_for_timeout(200)
                save(page, "settings.png")
                page.keyboard.press("Escape")
                page.click('.tab[data-tab="tools"]')
                page.wait_for_timeout(400)
                save(page, "tools.png")
            page.close()

        page = open_page(mobile=True)
        page.fill("#dict-query", "serendipity")
        page.press("#dict-query", "Enter")
        page.wait_for_timeout(1500)
        save(page, "phone.png")
        page.click("#mobile-dictionary-sheet")
        page.wait_for_timeout(600)
        save(page, "phone-dictionaries.png")
        page.close()

        page = open_page(mobile=True, dark=True)
        page.fill("#dict-query", "se")
        page.wait_for_timeout(800)
        save(page, "phone-index-dark.png")
        page.close()

        page = open_page(mobile=True)
        page.click("#dict-query")
        page.wait_for_timeout(800)
        save(page, "phone-groups.png")
        page.close()

        browser.close()


if __name__ == "__main__":
    main()
