"""Tests the app page (src/) in Chromium with a stand-in for the Tauri backend.

Covers the folder and file buttons, About, the mobile search area and Back steps,
"MDict-RT" from other apps, the definition menu, tapping a word to look it up,
the spacing between dictionaries, folding the folders of the dictionary list, and which
dictionary opens first.
"""
import http.server

from playwright.sync_api import sync_playwright

from support import ROOT, Quiet, Results, serve, serve_folder

FRAME = (ROOT / "src-tauri/src/entry-frame.html").read_text()


class Entries(Quiet):
    """Serves every dictionary entry as the real entry frame with some long text."""
    def do_GET(self):
        body = FRAME + ENTRY + "<p>more text</p>" * 120 + "</body></html>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body.encode())


ENTRY = """<p id=first>word</p><p id=tap>alpha beta</p>
<span id=toggle onclick="this.title = 'opened'">toggle</span>
<span id=scripted>scripted</span> <a id=link href="entry://linked">linked</a>
<script>document.getElementById("scripted").addEventListener("click", event => event.target.title = "ran")</script>"""
ANDROID = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36"


BACKEND = """(() => {
  const options = %s;
  const library = { errors: [], dictionary_order: [], dictionaries: [
    { id: 0, title: "Alpha", file: options.folders ? "English/a.mdx" : "a.mdx", entries: 10, resource_files: 0 },
    { id: 1, title: "Beta", file: options.folders ? "German/b.mdx" : "b.mdx", entries: 20, resource_files: 1 } ] };
  // Words for scrolling the word index: w0000 to w0999.
  const index = Array.from({ length: 1000 }, (_, i) => "w" + String(i).padStart(4, "0"));
  window.opened = [];
  window.reported = [];
  window.linked = [];
  const commands = {
    is_mobile_app: () => options.mobile,
    get_appearance: () => null,
    saved_folder: () => options.saved ? "/home/u/Dicts" : null,
    saved_files: () => [],
    choose_folder: () => "/home/u/New",
    choose_files: () => ["/d/a.mdx", "/d/b.mdx"],
    open_folder: ({ path }) => { opened.push(path); return structuredClone(library); },
    open_files: ({ paths }) => { opened.push(paths); return structuredClone(library); },
    suggest_words: ({ prefix, limit }) => prefix === "zzz" ? []
      : prefix.startsWith("w") ? index.filter(word => word.startsWith(prefix)).slice(0, limit)
      : ["one", "two", "three"],
    browse_words: ({ from, forward, limit }) => {
      if (!from.startsWith("w")) return [];
      const at = index.indexOf(from);
      return forward ? index.slice(at + 1, at + 1 + limit) : index.slice(Math.max(0, at - limit), at);
    },
    // Word groups: the next letter after the prefix, as the real index_groups gives them.
    index_groups: ({ prefix, dictionary }) => {
      const words = dictionary === 1 ? ["three", "two"] : ["-ism", "1st", "one", "three", "two", ...index];
      const counts = new Map();
      for (const word of words.filter(word => word.startsWith(prefix))) {
        const group = word.slice(0, prefix.length + 1);
        counts.set(group, (counts.get(group) ?? 0) + 1);
      }
      return [...counts].sort(([a], [b]) => a < b ? -1 : 1);
    },
    similar_words: ({ word }) => word === "zzz" ? ["zoo", "zap"] : [],
    lookup_word: ({ word }) => word === "zzz" ? [] : [{ dict_id: 0 }, { dict_id: 1 }],
    external_word: () => options.shared ?? null,
    focus_startup_lookup: ({ always }) => {
      if (always) document.getElementById("dict-query").focus();
      return true;
    },
    selection_changed: ({ text }) => { reported.push(text); },
    save_preferences: () => null,
    get_history: () => options.history ?? { words: [], pinned: [] },
    save_history: ({ words, pinned }) => { window.savedHistory = words; window.savedPinned = pinned; },
    open_project_page: ({ page }) => { linked.push(page); },
  };
  window.__TAURI__ = { core: {
    convertFileSrc: () => options.entries,
    invoke: async (command, args) => command in commands ? commands[command](args || {}) : [],
  } };
})()"""


def main():
    results = Results()
    check = results.check
    app = serve_folder(ROOT / "src", 8301)
    entries = serve(Entries, 8302)

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch()

        def open_page(mobile=False, saved=False, shared=None, folders=False, history=None):
            page = browser.new_page(viewport={"width": 390 if mobile else 1180, "height": 700},
                                    user_agent=ANDROID if mobile else None)
            options = {"mobile": mobile, "saved": saved, "shared": shared, "entries": entries, "folders": folders,
                       "history": history}
            page.add_init_script(BACKEND % __import__("json").dumps(options))
            page.goto(app + "index.html")
            page.wait_for_timeout(600)
            return page

        def headword(page):
            return page.inner_text(".headword")

        # On a phone a definition opens with the search area hidden: tap Search first, as
        # a reader would.
        def reveal_search(page):
            if page.is_visible("#show-mobile-search"):
                page.click("#show-mobile-search")
                page.wait_for_timeout(300)

        def look_up(page, word):
            reveal_search(page)
            page.fill("#dict-query", word)
            page.press("#dict-query", "Enter")
            page.wait_for_timeout(500)

        # Desktop: choosing dictionaries, Settings and About.
        page = open_page()
        in_settings = "document.getElementById('library-controls').closest('dialog') !== null"
        check("tabs are in order", page.locator(".tab").all_inner_texts()
              == ["Dictionary", "Dictionary Tools", "Character Components"])
        check("folder and file buttons start in the toolbar",
              not page.evaluate(in_settings) and page.is_visible("#choose-files"))
        page.click("#about-dictionaries")
        check("the credit is above the About title",
              page.evaluate("document.querySelector('#definitions > :first-child').className") == "app-credit")
        check("About without dictionaries shows only the credit",
              page.locator("#definitions > *").count() == 2
              and page.inner_text(".app-credit").startswith("MDict-RT is an .mdx/.mdd dictionary tool built with Rust and Tauri"))
        page.click("#choose-folder")
        page.wait_for_timeout(300)
        check("loading a folder shows the word prompt", "Type a word" in page.inner_text("#definitions"))
        check("the buttons move to Settings", page.evaluate(in_settings))
        page.click("#open-settings")
        check("Settings shows the folder", page.inner_text("#folder-label") == "/home/u/New")
        page.click("#check-updates")
        page.click('#settings-about ~ .settings-card [data-link="sponsor"]')
        check("About opens the latest release and the sponsor page", page.evaluate("linked") == ["releases", "sponsor"])
        page.click("#choose-files")
        page.wait_for_timeout(300)
        check("Choose files opens the chosen files",
              page.evaluate("opened.at(-1)") == ["/d/a.mdx", "/d/b.mdx"]
              and not page.evaluate("document.getElementById('settings-dialog').open"))

        look_up(page, "one")
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        frame.evaluate("""() => { const range = document.createRange();
            range.selectNodeContents(document.getElementById('first')); getSelection().addRange(range); }""")
        frame.click("#first", button="right")
        page.wait_for_timeout(300)
        check("desktop shows its own menu for a selected word", page.is_visible("#definition-menu")
              and page.locator("#definition-menu button").all_inner_texts() == ["Look up", "Copy", "Select all"])
        page.click("#definition-select-all")
        page.wait_for_timeout(300)
        check("Select all selects the whole entry", frame.evaluate("getSelection().toString()").startswith("word")
              and "more text" in frame.evaluate("getSelection().toString()"))
        frame.evaluate("getSelection().removeAllRanges()")

        def tap(selector, x=3, y=4):
            frame.click(selector, position={"x": x, "y": y})
            page.wait_for_timeout(400)
            return headword(page)

        check("tapping a word does nothing by default", tap("#tap") == "one")
        page.click("#open-settings")
        page.check("#settings-tap-lookup")
        page.click("text=Save settings")
        page.wait_for_timeout(300)
        check("tapping a word looks it up", tap("#tap") == "alpha")
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        width = frame.evaluate("(() => { const r = document.createRange(); r.selectNodeContents(tap); return r.getBoundingClientRect().width; })()")
        check("tapping the second word looks it up", tap("#tap", x=width - 3) == "beta")
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        check("tapping blank space does nothing", tap("#tap", x=width + 60) == "beta")
        check("tapping an onclick control does nothing", tap("#toggle") == "beta"
              and frame.evaluate("toggle.title") == "opened")
        check("tapping something a script handles does nothing", tap("#scripted") == "beta"
              and frame.evaluate("scripted.title") == "ran")
        check("links still work", tap("#link") == "linked")
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        frame.evaluate("document.body.style.zoom = 22 / 15")
        width = frame.evaluate("(() => { const r = document.createRange(); r.selectNodeContents(tap); return r.getBoundingClientRect().width; })()")
        check("tapping works with large text", tap("#tap", x=width - 3) == "beta")
        page.click("#open-settings")
        page.uncheck("#settings-tap-lookup")
        page.click("text=Save settings")
        page.wait_for_timeout(300)
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        check("turning it off stops it", tap("#tap") == "beta")
        look_up(page, "one")
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        page.keyboard.press("Escape")
        page.click("text=Expand all")
        page.wait_for_timeout(400)
        gap = page.evaluate("""(() => { const [a, b] = document.querySelectorAll('.dict-result');
            return b.getBoundingClientRect().top - a.getBoundingClientRect().bottom; })()""")
        check(f"dictionaries are {gap}px apart", gap == 8)

        page.fill("#dict-query", "two")
        page.click("#dict-search")
        page.wait_for_timeout(500)
        check("the search button looks up the word", headword(page) == "two")

        # The word list shows 50 words at a time; ▲ and ▼ turn to the words before and after.
        page.fill("#dict-query", "w05")
        page.wait_for_timeout(600)
        words = lambda: page.locator(".word").all_inner_texts()
        selected = lambda: page.inner_text(".word.selected")
        def more(button):
            page.click(button)
            page.wait_for_timeout(400)
        check("typing lists the words that start with it", words()[0] == "w0500" and len(words()) == 50)
        check("while typing there is no path", not page.is_visible("#index-path"))
        check("with ▲ and ▼ for the words around it", page.inner_text("#index-earlier") == "▲"
              and page.inner_text("#index-later") == "▼")
        page.keyboard.press("ArrowDown")
        check("Down picks the first match and puts it in the search box, selected",
              selected() == "w0500" and page.evaluate("""(() => { const input = document.getElementById('dict-query');
                  return input.value === 'w0500' && input.selectionStart === 0 && input.selectionEnd === 5; })()"""))
        more("#index-later")
        check("▼ shows the next 50 words", words()[0] == "w0550" and words()[-1] == "w0599")
        more("#index-earlier")
        more("#index-earlier")
        check("▲ shows the 50 before", words()[0] == "w0450" and words()[-1] == "w0499")
        for _ in range(15):
            if not page.is_visible("#index-later"):
                break
            more("#index-later")
        check("▼ goes to the end of the index", words()[-1] == "w0999" and len(words()) == 50
              and not page.is_visible("#index-later"))
        for _ in range(25):
            if not page.is_visible("#index-earlier"):
                break
            more("#index-earlier")
        check("and ▲ to its start", words()[0] == "w0000" and not page.is_visible("#index-earlier")
              and page.is_visible("#index-later"))
        page.fill("#dict-query", "w05")
        page.wait_for_timeout(600)
        page.keyboard.press("ArrowDown")
        page.keyboard.press("ArrowUp")
        page.wait_for_timeout(400)
        check("Up from the first word shows the page before", selected() == "w0499" and words()[0] == "w0450")
        page.wait_for_timeout(300)
        check("and the path of the word looked up", page.locator("#index-path button").all_inner_texts()
              == ["All", "W0", "W04", "W049"])
        page.fill("#dict-query", "w03")
        page.wait_for_timeout(600)
        page.locator(".word", has_text="w0302").click()
        page.wait_for_timeout(400)
        check("choosing a word puts it in the search box, selected, ready for a new word",
              headword(page) == "w0302" and page.evaluate("""(() => { const input = document.getElementById('dict-query');
                  return document.activeElement === input && input.value === 'w0302'
                    && input.selectionStart === 0 && input.selectionEnd === 5; })()"""))
        page.click("#dict-query")
        check("clicking into the search box edits it normally", page.evaluate("""(() => {
            const input = document.getElementById('dict-query'); return input.selectionStart === input.selectionEnd; })()"""))
        page.fill("#dict-query", "")
        page.wait_for_timeout(600)

        # With an empty search box, the word index is groups to choose, deeper and deeper.
        groups = lambda: page.locator(".index-group span").all_inner_texts()
        path = lambda: page.locator("#index-path button").all_inner_texts()
        def choose(label):
            page.locator(".index-group", has=page.locator(f"span:text-is('{label}')")).click()
            page.wait_for_timeout(400)
        check("an empty search shows # and the first letters",
              page.is_visible("#index-groups") and not page.is_visible("#word-list") and groups() == ["#", "O", "T", "W"])
        check("the path is hidden at the top", not page.is_visible("#index-path"))
        choose("W")
        check("a group with one group under it opens that one", groups()[:2] == ["W00", "W01"] and path() == ["All", "W0"])
        choose("W05")
        choose("W050")
        check("a small group lists its words", page.is_visible("#word-list") and words()[0] == "w0500"
              and path() == ["All", "W0", "W05", "W050"])
        page.locator("#index-path button", has_text="W0").first.click()
        page.wait_for_timeout(400)
        check("the path goes back up", groups()[0] == "W00" and path() == ["All", "W0"])
        page.locator("#index-path button", has_text="All").click()
        page.wait_for_timeout(400)
        check("All goes back to the top", groups() == ["#", "O", "T", "W"] and not page.is_visible("#index-path"))
        choose("#")
        check("# holds the words that start with a digit or symbol", groups() == ["-", "1"])
        # By default the dictionaries are named by their files: b.mdx is "b".
        check("Words from lists the dictionaries",
              page.locator("#index-dictionary option").all_inner_texts() == ["All dictionaries", "a", "b"])
        page.select_option("#index-dictionary", value="1")
        page.wait_for_timeout(400)
        check("Words from shows the groups of one dictionary", groups() == ["T"] and not page.is_visible("#index-path"))
        page.fill("#dict-query", "t")
        page.wait_for_timeout(400)
        check("typing shows the word list again", page.is_visible("#word-list") and not page.is_visible("#index-groups"))
        page.select_option("#index-dictionary", value="")
        look_up(page, "w0505")
        page.wait_for_timeout(400)
        check("an open word shows the groups it is in", page.is_visible("#word-list")
              and path() == ["All", "W0", "W05", "W050"])
        page.locator("#index-path button", has_text="W05").first.click()
        page.wait_for_timeout(400)
        check("a step of its path shows that group", groups()[0] == "W050" and page.is_visible("#index-groups")
              and page.input_value("#dict-query") == "w0505" and headword(page) == "w0505")
        choose("W051")
        page.locator(".word", has_text="w0512").click()
        page.wait_for_timeout(400)
        check("a word chosen there is looked up and shown in the search box",
              headword(page) == "w0512" and page.input_value("#dict-query") == "w0512" and page.is_visible("#word-list"))
        page.fill("#dict-query", "w07")
        page.wait_for_timeout(400)
        check("typing leaves the groups", words()[0] == "w0700" and not page.is_visible("#index-path"))
        page.fill("#dict-query", "")
        page.wait_for_timeout(400)

        # History: the words looked up, and removing them from Back and Forward too.
        recent = lambda: page.locator(".history-word").all_inner_texts()
        close_history = lambda: (page.click("#history-dialog .primary"), page.wait_for_timeout(200))
        step = lambda button: (page.click(button), page.wait_for_timeout(400))
        for word in ["one", "two", "three"]:
            look_up(page, word)
        page.click("#dict-recent")
        check("History lists the words looked up, newest first", recent()[:3] == ["three", "two", "one"])
        page.wait_for_timeout(300)
        check("the history is saved for the next start", page.evaluate("window.savedHistory")[-3:] == ["one", "two", "three"])
        page.locator(".history-remove").nth(1).click()
        check("a word can be removed from it", recent()[:2] == ["three", "one"] and "two" not in recent())
        close_history()
        step("#dict-back")
        check("Back skips the removed word", headword(page) == "one")
        step("#dict-forward")
        check("and so does Forward", headword(page) == "three")
        page.click("#dict-recent")
        page.locator(".history-remove").first.click()
        close_history()
        check("after removing the word shown, Forward has nowhere to go", page.is_disabled("#dict-forward"))
        step("#dict-back")
        check("and Back goes to the word before it", headword(page) == "one")
        look_up(page, "two")
        page.click("#dict-recent")
        page.locator(".history-pin").nth(1).click()
        check("a pinned word stays in its place, marked", recent()[:2] == ["two", "one"]
              and page.get_attribute(".history-pin >> nth=1", "aria-pressed") == "true")
        page.click("#history-clear")
        check("Clear all leaves the pinned words", recent() == ["one"] and page.is_disabled("#history-clear"))
        close_history()
        check("and Back still goes to the pinned word, but nowhere else",
              page.is_enabled("#dict-back") and page.is_disabled("#dict-forward"))
        page.wait_for_timeout(600)
        check("the pinned words are saved", page.evaluate("window.savedPinned") == ["one"])
        page.click("#dict-recent")
        page.locator(".history-remove").first.click()
        check("removing a pinned word by hand empties it", recent() == [] and page.is_visible("#history-empty"))
        close_history()
        page.wait_for_timeout(600)
        check("and the saved history too",
              page.evaluate("window.savedHistory") == [] and page.evaluate("window.savedPinned") == [])
        restarted = open_page(saved=True, history={"words": ["one", "two"], "pinned": ["three"]})
        check("a saved history comes back at the next start",
              restarted.is_enabled("#dict-back") and restarted.is_disabled("#dict-forward"))
        restarted.click("#dict-recent")
        check("with its pinned words, after the history", restarted.locator(".history-word").all_inner_texts() == ["two", "one", "three"])
        restarted.click("#history-dialog .primary")
        restarted.click("#dict-back")
        restarted.wait_for_timeout(400)
        check("and Back opens its newest word", headword(restarted) == "two")
        restarted.close()

        # Mobile: the search area, Back, and words sent from other apps.
        page = open_page(mobile=True, saved=True, shared="zebra")
        hidden = lambda: page.evaluate("document.getElementById('tab-dictionary').classList.contains('reading-mode')")
        back = lambda: (page.evaluate("window.mdictBack()"), page.wait_for_timeout(300))[0]
        scroll = lambda y: (page.evaluate("y => document.getElementById('definitions').scrollTop = y", y),
                            page.wait_for_timeout(200))

        check("a word sent while starting is looked up", headword(page) == "zebra")
        check("the file button is hidden in the mobile app", page.evaluate("document.getElementById('choose-files').hidden"))
        look_up(page, "one")
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        frame.evaluate("""() => { const range = document.createRange();
            range.selectNodeContents(document.getElementById('first')); getSelection().addRange(range); }""")
        frame.click("#first", button="right")
        page.wait_for_timeout(300)
        check("Android leaves the menu to the system", not page.is_visible("#definition-menu"))
        page.evaluate("""() => { const range = document.createRange();
            range.selectNodeContents(document.querySelector('.headword'));
            getSelection().removeAllRanges(); getSelection().addRange(range); }""")
        page.click(".headword", button="right")
        page.wait_for_timeout(300)
        check("Android leaves the menu to the system for page text too", not page.is_visible("#definition-menu"))
        page.evaluate("getSelection().removeAllRanges()")
        page.wait_for_timeout(200)
        check("Look up in the Android menu looks up page text after the selection is cleared",
              page.evaluate("window.mdictLookupSelection()") and (page.wait_for_timeout(400) or headword(page) == "one"))
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        frame.evaluate("""() => { const range = document.createRange();
            range.selectNodeContents(document.getElementById('first')); getSelection().addRange(range); }""")
        page.wait_for_timeout(200)
        frame.evaluate("getSelection().removeAllRanges()")
        page.wait_for_timeout(200)
        check("Look up in the Android menu looks up entry text after the selection is cleared",
              page.evaluate("window.mdictLookupSelection()") and (page.wait_for_timeout(400) or headword(page) == "word"))
        check("with nothing selected since, it does nothing", page.evaluate("window.mdictLookupSelection()") is False)
        check("selections are reported for the system menu", page.evaluate("reported").count("word") >= 1
              and "one" in page.evaluate("reported"))
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        reveal_search(page)
        page.click("#show-mobile-definitions")
        page.evaluate("document.activeElement.blur()")
        page.click("#dict-query")
        check("tapping the search box shows the word index", page.is_visible("#word-index"))
        check("the search box clears the reported selection", page.evaluate("reported.at(-1)") == "")
        page.click("#show-mobile-definitions")
        page.locator("#dict-query").press_sequentially("tw")
        check("typing shows the word index", page.is_visible("#word-index"))
        page.press("#dict-query", "Enter")
        page.wait_for_timeout(400)
        check("a definition opens with the search area hidden", hidden())
        page.click("#show-word-index")
        page.wait_for_timeout(300)
        check("the phone shows the path too",
              page.locator("#index-path button").all_inner_texts() == ["All", "T"])
        page.click("#show-mobile-definitions")
        page.evaluate("document.activeElement.blur()")
        page.wait_for_timeout(800)

        check("the word index shows it", not hidden())
        scroll(600)
        check("scrolling down hides the search area", hidden())
        scroll(300)
        check("scrolling up part of the way keeps it hidden", hidden())
        scroll(0)
        check("scrolling back to the top keeps it hidden", hidden())
        # Looking up "tw" above replaced the entry frames.
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        page.wait_for_timeout(100)
        frame.evaluate("parent.postMessage({ type: 'swipe', value: 1 }, '*')")
        page.wait_for_timeout(300)
        check("pulling down once more at the top shows it", not hidden())
        frame.evaluate("parent.postMessage({ type: 'lookup', value: 'two' }, '*')")
        page.wait_for_timeout(400)
        check("a linked word hides it", headword(page) == "two" and hidden())
        check("Back and Forward show beside Search while it is hidden",
              page.is_visible("#mobile-back") and page.is_visible("#mobile-forward")
              and page.is_enabled("#mobile-back"))
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        frame.evaluate("parent.postMessage({ type: 'swipe', value: 1 }, '*')")
        page.wait_for_timeout(300)
        check("swiping down at the top shows it", not hidden() and not page.is_visible("#mobile-back"))
        short = page.evaluate("(d => d.scrollHeight <= d.clientHeight + 1)(document.getElementById('definitions'))")
        frame.evaluate("parent.postMessage({ type: 'swipe', value: -1 }, '*')")
        page.wait_for_timeout(300)
        check("swiping up hides it when the definition cannot scroll", hidden() == short)
        frame.evaluate("parent.postMessage({ type: 'lookup', value: 'two' }, '*')")
        page.wait_for_timeout(400)
        page.click("#show-mobile-search")
        check("Search shows it", not hidden())
        page.wait_for_timeout(200)
        check("Search is ready to type, with the word selected", page.evaluate("""(() => {
            const input = document.getElementById('dict-query');
            return document.activeElement === input && input.value.length > 0
              && input.selectionStart === 0 && input.selectionEnd === input.value.length; })()"""))
        page.click("#show-word-index")
        page.locator(".word", has_text="three").click()
        page.wait_for_timeout(400)
        check("choosing from the word index hides it again", headword(page) == "three" and hidden())
        check("MDict-RT from another app opens the word",
              page.evaluate("window.mdictExternalLookup('one')") and (page.wait_for_timeout(400) or headword(page) == "one"))

        page.click("#show-mobile-search")
        page.click("#show-word-index")
        check("Back from the word index leaves the app", back() is False and page.is_visible("#word-index"))
        page.click("#show-mobile-definitions")
        page.click("#open-settings")
        check("Back closes Settings", back() and not page.evaluate("document.getElementById('settings-dialog').open"))
        page.click("#about-dictionaries")
        page.wait_for_timeout(300)
        back()
        check("Back leaves About", headword(page) == "one")
        scroll(600)
        check("Back from a definition goes to the word search",
              back() and page.is_visible("#word-index") and not hidden())
        page.wait_for_timeout(200)
        check("ready to type a new word, with the old one selected", page.evaluate("""(() => {
            const input = document.getElementById('dict-query');
            return document.activeElement === input && input.value.length > 0
              && input.selectionStart === 0 && input.selectionEnd === input.value.length; })()"""))
        check("and then leaves the app", back() is False)
        look_up(page, "zzz")
        check("a word with no entry shows the search area", not hidden())
        check("a word with no entry offers similar words",
              page.locator(".spelling-suggestions button").all_inner_texts() == ["zoo", "zap"])
        page.click(".spelling-suggestions >> text=zap")
        page.wait_for_timeout(400)
        check("choosing a similar word looks it up", headword(page) == "zap")
        page.close()

        # Dictionaries in two folders: folding them, and the dictionary opened first.
        page = open_page(folders=True)
        page.click("#choose-folder")
        page.wait_for_timeout(300)
        look_up(page, "one")
        folders = "[...document.querySelectorAll('#dictionary-jump-list .jump-folder')].map(folder => folder.open)"
        opened = "[...document.querySelectorAll('.dict-result')].map(section => !section.classList.contains('collapsed'))"
        check("the dictionary list shows both folders", page.evaluate(folders) == [True, True])
        check("the fold button shows with two folders",
              page.is_visible("#jump-fold") and page.inner_text("#jump-fold") == "−")
        page.click("#dictionary-jump-list .jump-folder >> nth=0 >> summary")
        page.wait_for_timeout(200)
        look_up(page, "two")
        check("a folded folder stays folded for the next word",
              headword(page) == "two" and page.evaluate(folders) == [False, True])
        page.click("#jump-fold")
        page.wait_for_timeout(200)
        check("the fold button folds every folder",
              page.evaluate(folders) == [False, False] and page.inner_text("#jump-fold") == "+")
        page.click("#jump-fold")
        page.wait_for_timeout(200)
        check("and unfolds them all", page.evaluate(folders) == [True, True])
        check("the first dictionary opens first", page.evaluate(opened) == [True, False])
        page.click(".dict-result >> nth=1 >> .dict-title")
        page.wait_for_timeout(200)
        look_up(page, "three")
        check("by default the dictionary opened last opens for the next word", page.evaluate(opened) == [False, True])
        page.click("#open-settings")
        check("Settings lists the dictionaries to open first",
              page.locator("#settings-open-first option").all_inner_texts() == ["First dictionary", "a", "b"])
        check("the theme is green and light by default",
              page.input_value("#settings-theme") == "green-light"
              and page.evaluate("document.documentElement.dataset.color") == "green")
        check("Settings offers each colour light and dark",
              len(page.locator("#settings-theme option").all()) == 12)
        page.select_option("#settings-theme", "purple-dark")
        page.click("text=Save settings")
        page.wait_for_timeout(300)
        check("a chosen theme colours the page",
              page.evaluate("[document.documentElement.dataset.color, document.documentElement.dataset.theme]") == ["purple", "dark"]
              and page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()") == "#7c4ddb")
        page.click("#open-settings")
        check("and Settings shows it next time", page.input_value("#settings-theme") == "purple-dark")
        page.select_option("#settings-theme", "green-light")
        page.select_option("#settings-open-first", "German/b.mdx")
        page.uncheck("#settings-open-last")
        page.click("text=Save settings")
        page.wait_for_timeout(300)
        page.click(".dict-result >> nth=0 >> .dict-title")
        page.wait_for_timeout(200)
        look_up(page, "two")
        check("the chosen dictionary opens first", page.evaluate(opened) == [False, True])
        page.click("#open-settings")
        page.select_option("#settings-open-first", "")
        page.check("#settings-open-last")
        page.click("text=Save settings")
        page.wait_for_timeout(300)
        page.click(".dict-result >> nth=0 >> .dict-title")
        page.wait_for_timeout(200)
        look_up(page, "one")
        check("the dictionary opened last opens again", page.evaluate(opened) == [True, False])
        page.click("#dictionary-jump-list button >> nth=1")
        page.wait_for_timeout(200)
        look_up(page, "two")
        check("a dictionary picked in the list is the last opened one", page.evaluate(opened) == [False, True])
        page.close()

        # On a phone the Dictionaries sheet opens with a folder folded.
        page = open_page(mobile=True, saved=True, folders=True)
        external = lambda word: (page.evaluate(f"window.mdictExternalLookup('{word}')"), page.wait_for_timeout(400))
        external("one")
        page.click("#mobile-dictionary-sheet")
        page.wait_for_timeout(300)
        page.click("#dictionary-sheet-list .jump-folder >> nth=0 >> summary")
        page.keyboard.press("Escape")
        page.wait_for_timeout(200)
        external("two")
        page.click("#mobile-dictionary-sheet")
        page.wait_for_timeout(300)
        check("the phone sheet opens with a folder folded",
              page.evaluate("document.getElementById('dictionary-sheet').open")
              and page.is_visible("#sheet-fold"))
        page.click("#sheet-fold")
        page.wait_for_timeout(200)
        check("folding all keeps the phone sheet open", page.evaluate("document.getElementById('dictionary-sheet').open"))

        browser.close()
    results.finish()


if __name__ == "__main__":
    main()
