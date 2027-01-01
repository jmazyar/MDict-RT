"""Tests the web version (docs/web) in Chromium, Firefox and WebKit with generated dictionaries.

Covers adding .mdd files later, dictionary scripts and stylesheets, pictures loaded by
scripts, embedded fonts, javascript: links, tapping a word, and that entries cannot send anything to other sites.
"""
import base64
import tempfile
from pathlib import Path

from playwright.sync_api import sync_playwright

from support import (NEW_DEFINITIONS, ROOT, Quiet, Results, entry_frame, mark_stale, mdict, png, serve,
                     serve_folder, until, wait_for)

ENTRY = b"""<link rel=stylesheet href=s.css><script src="lib.js"></script>
<span id=more onclick="toggle()">More</span><div id=part style="display:none">hidden part</div>
<a id=jslink href="javascript:void(document.getElementById('part').title='js')">js</a>
<img id=plain src="/img/a.png"><img id=swap width=20 height=20 src="img/plus.png"
 onclick="this.src = this.src.indexOf('plus.png') > 0 ? 'img/a.png' : 'img/plus.png'">
<span id=enlarge onclick="big()">Enlarge</span><div id=box></div>
<img id=missing src="img/a.png" onerror="this.title='failed'">
<form><b id=inform>form text</b></form><details id=details><summary>S</summary>x</details>
<a id=link href="entry://pear">pear</a><script>window.inline = 1</script>
<div onclick="event.stopPropagation()"><a id=stopped href="entry://pear">stopped</a></div>"""
SCRIPT = (b"function toggle(){var m=document.getElementById('part');m.style.display=m.style.display=='none'?'block':'none'}"
          b"function big(){document.getElementById('box').innerHTML='<img id=large src=\"img/a.png\">'}")


class Outside(Quiet):
    """Stands in for another website and records every request it receives."""
    hits = []

    def do_GET(self):
        Outside.hits.append(self.path)
        self.send_response(204)
        self.end_headers()


def main():
    results = Results()
    check = results.check
    folder = Path(tempfile.mkdtemp())
    (folder / "Fruit.mdx").write_bytes(mdict([("apple", ENTRY), ("pear", b"<p id=pear>apple green</p>")], title="Fruit"))
    # Headwords for the search options: punctuation, accents, Chinese characters, base forms.
    (folder / "Second.mdx").write_bytes(mdict([
        ("apple", b"<p id=second>second</p>"), ("\u201cKamehameha the Great.\u201d", b"<p id=king>king</p>"),
        ("caf\u00e9", b"<p id=with-accent>with accent</p>"), ("cafe", b"<p id=no-accent>no accent</p>"),
        ("\u6f22\u5b57", b"<p id=hanzi>hanzi</p>"), ("run", b"<p id=run>run</p>"),
        ("bank (1)", b"<p id=bank1>river</p>"), ("bank (2)", b"<p id=bank2>money</p>"),
    ], title="Second"))
    # Fonts embedded in a stylesheet often use an application/x-font-* type.
    font = base64.b64encode(next(Path("/usr/share/fonts").rglob("*.ttf")).read_bytes())
    style = (b"#more{color:rgb(1,2,3)} @font-face{font-family:Embedded;"
             b"src:url(data:application/x-font-ttf;charset=utf-8;base64," + font + b") format('truetype')}")
    (folder / "Fruit.mdd").write_bytes(mdict([("\\img\\a.png", png()), ("\\img\\plus.png", png()),
                                              ("\\lib.js", SCRIPT), ("\\s.css", style)], resource=True))
    site = serve_folder(ROOT / "docs/web", 8311)
    outside = serve(Outside, 8312)

    with sync_playwright() as playwright:
        for engine in ("chromium", "firefox", "webkit"):
            print(f"-- {engine}")
            browser = getattr(playwright, engine).launch()
            page = browser.new_page(viewport={"width": 1100, "height": 800})
            results.watch(page)
            page.goto(site)
            page.wait_for_selector(".placeholder button")

            def pick(button, files):
                with page.expect_file_chooser() as chooser:
                    page.click(button)
                chooser.value.set_files(files)

            # Looks up a word and gives the first entry's frame once it has loaded (None
            # when the word has no entry).
            def look_up(word="apple"):
                mark_stale(page)
                page.fill("#dict-query", word)
                page.press("#dict-query", "Enter")
                wait_for(page, NEW_DEFINITIONS)
                if not page.locator(".dict-frame:not([data-stale])").count():
                    return None
                return entry_frame(page)

            headword_is = lambda word: until(page, lambda: page.inner_text(".headword") == word)
            placeholder_has = lambda text: until(page, lambda: text in page.inner_text(".placeholder"))
            settings_closed = "!document.getElementById('settings-dialog').open"

            loaded = lambda entry, id: entry.evaluate("id => document.getElementById(id)?.naturalWidth === 1", id)

            if engine == "chromium":
                manifest = page.evaluate("""fetch(document.querySelector('link[rel=manifest]').href).then(r => r.json())""")
                check("the site can be installed as an app", manifest["display"] == "standalone"
                      and {icon["sizes"] for icon in manifest["icons"]} >= {"256x256", "512x512"})
                check("its files are kept for offline use", page.evaluate("""Promise.race([
                    navigator.serviceWorker.ready.then(() => caches.keys()).then(keys => keys.some(key => key.startsWith('mdict-rt-'))),
                    new Promise(done => setTimeout(() => done(false), 10000))])"""))
                page.goto(site + "?install")
                page.wait_for_selector("#install-dialog[open]", timeout=5000)
                check("the install link shows how to install", "?" not in page.url)
                page.goto(site)
                page.wait_for_selector(".placeholder button")

            pick(".placeholder button:has-text('Choose files')", [str(folder / "Fruit.mdd")])
            check("an .mdd on its own is explained", placeholder_has("at least one .mdx"))
            pick(".placeholder button:has-text('Choose files')", [str(folder / "Fruit.mdx"), str(folder / "Second.mdx")])
            check("a missing .mdd is pointed out", placeholder_has("No .mdd files were selected for Fruit"))
            entry = look_up()
            page.wait_for_timeout(500)  # Time for a picture that should not load.
            check("pictures are missing without it", entry is not None and not loaded(entry, "plain"))
            page.fill("#dict-query", "")
            page.click("#open-settings")
            pick("#choose-files", [str(folder / "Fruit.mdd")])
            check("adding the .mdd updates the note", placeholder_has("selected for Second."))

            entry = look_up()
            # A missing entry fails the checks that use it, without stopping the other checks.
            click = lambda selector: entry is not None and entry.click(selector)
            check("pictures load", entry is not None and until(page, lambda: loaded(entry, "plain")))
            check("inline and .mdd scripts run", entry is not None
                  and until(page, lambda: entry.evaluate("window.inline === 1 && typeof toggle === 'function'")))
            check("stylesheets apply", entry is not None
                  and until(page, lambda: entry.evaluate("getComputedStyle(more).color") == "rgb(1, 2, 3)"))
            check("embedded fonts load", entry is not None and entry.evaluate(
                "document.fonts.load('16px Embedded').then(fonts => fonts.some(font => font.status === 'loaded'))"))
            click("#more")
            check("a collapsed part opens", entry is not None and until(page, lambda: entry.is_visible("#part")))
            click("#more")
            check("and closes", entry is not None and until(page, lambda: not entry.is_visible("#part")))
            click("#jslink")
            check("javascript: links run", entry is not None and until(page, lambda: entry.evaluate("part.title") == "js"))
            page.wait_for_timeout(300)  # Time for a load error that should not happen.
            check("no false load errors", entry is not None and entry.evaluate("missing.title") == "")
            click("#swap")
            check("a script swaps a picture", entry is not None
                  and until(page, lambda: entry.evaluate("swap.src").endswith("img/a.png") and loaded(entry, "swap")))
            click("#swap")
            check("and swaps it back", entry is not None
                  and until(page, lambda: entry.evaluate("swap.src").endswith("plus.png") and loaded(entry, "swap")))
            click("#enlarge")
            check("a picture added by a script loads", entry is not None and until(page, lambda: loaded(entry, "large")))
            if entry is not None:
                entry.evaluate("() => { missing.src = 'img/none.png'; }")
            check("a missing picture still reports an error", entry is not None
                  and until(page, lambda: entry.evaluate("missing.title") == "failed"))
            check("new Image() loads from the .mdd", entry is not None and entry.evaluate("""new Promise(done => { const image = new Image();
                image.onload = () => done(image.naturalWidth); image.onerror = () => done(-1); image.src = 'img/a.png'; })""") == 1)
            check("forms and details are kept", entry is not None and entry.is_visible("#inform") and entry.is_visible("#details"))
            page.click(".dict-title >> nth=1")
            # The first entry's frame stays; the second one is made when its section opens.
            second = entry_frame(page, 1)
            check("a second dictionary opens", second is not None and until(page, lambda: second.is_visible("#second")))
            page.click(".dict-title >> nth=0")
            click("#link")
            check("entry links look up the word", entry is not None and headword_is("pear"))
            entry = look_up()
            click("#stopped")
            # Some dictionaries stop clicks inside a part they open, as for an example's sound.
            check("a link whose click the entry stops still opens", entry is not None and headword_is("pear"))
            page.fill("#dict-query", "aple")
            page.press("#dict-query", "Enter")
            check("a misspelled word offers similar words",
                  until(page, lambda: page.locator(".spelling-suggestions button").all_inner_texts() == ["apple"]))
            page.click(".spelling-suggestions >> text=apple")
            check("choosing a similar word looks it up", headword_is("apple"))
            browse = lambda word, forward: page.evaluate(
                "([from, forward]) => mdictWeb.invoke('browse_words', { from, forward, limit: 5 })", [word, forward])
            king = "\u201cKamehameha the Great.\u201d"
            check("the word index scrolls both ways",
                  browse("apple", True) == ["bank (1)", "bank (2)", "cafe", "caf\u00e9", "pear"]
                  and browse("pear", False) == ["apple", "bank (1)", "bank (2)", "cafe", "caf\u00e9"]
                  and browse("pear", True) == ["run", king, "\u6f22\u5b57"])
            groups = lambda prefix: page.evaluate("prefix => mdictWeb.invoke('index_groups', { prefix, dictionary: null })", prefix)
            # The word index lists the headwords as written: the one in quotes is under \u201c.
            check("the word index has groups",
                  groups("") == [["a", 1], ["b", 2], ["c", 2], ["p", 1], ["r", 1], ["\u201c", 1], ["\u6f22", 1]]
                  and groups("APP") == [["appl", 1]] and groups("apple") == [["apple", 1]])
            suggest = lambda prefix, anywhere=False: page.evaluate(
                "([prefix, anywhere]) => mdictWeb.invoke('suggest_words', { prefix, limit: 5, anywhere })", [prefix, anywhere])
            check("punctuation is ignored", suggest("Kameha") == [king] and suggest("cafe") == ["cafe", "caf\u00e9"])
            check("a search can find words inside headwords",
                  suggest("great") == [] and suggest("great", True) == [king])
            entry = look_up("Kamehameha the Great")
            check("a headword in quotes is looked up without them", entry is not None and entry.is_visible("#king"))
            entry = look_up("cafe")
            check("an exact spelling opens only its own entry",
                  entry is not None and entry.is_visible("#no-accent") and not entry.is_visible("#with-accent"))
            entry = look_up("CAF\u00c9")
            check("and the accented one its own",
                  entry is not None and entry.is_visible("#with-accent") and not entry.is_visible("#no-accent"))
            entry = look_up("bank")
            check("numbered entries are all shown", entry is not None and entry.is_visible("#bank1") and entry.is_visible("#bank2"))
            # Off by default: Chinese characters and English base forms.
            page.click("#open-settings")
            page.check("#settings-chinese-variants")
            page.check("#settings-base-forms")
            page.click("text=Save settings")
            # These options make the word index again: look the word up until that is done.
            check("Simplified Chinese finds Traditional",
                  until(page, lambda: (found := look_up("\u6c49\u5b57")) is not None and found.is_visible("#hanzi"),
                        timeout=20000))
            entry = look_up("running")
            check("an English word shows the entries of its base form",
                  entry is not None and page.inner_text(".headword") == "running" and entry.is_visible("#run"))
            look_up("pear")
            page.click("#open-settings")
            page.check("#settings-tap-lookup")
            page.click("text=Save settings")
            wait_for(page, settings_closed)
            # Time for the setting to reach the entry frame as a message.
            page.wait_for_timeout(300)
            frames = page.locator(".dict-frame")
            pear = frames.first.element_handle().content_frame() if frames.count() else None
            if pear is not None:
                pear.click("#pear", position={"x": 4, "y": 4})
            check("tapping a word looks it up", pear is not None and headword_is("apple"))

            entry = entry_frame(page)
            check("entries cannot reach the page", entry is not None and entry.evaluate(
                "() => { try { parent.document.title; return false; } catch { return true; } }"))
            Outside.hits.clear()
            if entry is not None:
                entry.evaluate(f"""() => {{ fetch('{outside}fetch').catch(() => {{}});
                new Image().src = '{outside}image';
                setTimeout(() => {{ location.href = '{outside}leave'; }}, 0); }}""")
            page.wait_for_timeout(1000)
            sent = [path for path in Outside.hits if path in ("/fetch", "/image", "/leave")]
            check(f"entries cannot send anything to other sites {sent}", not sent)
            browser.close()
    results.finish()


if __name__ == "__main__":
    main()
