"""Tests the app page (src/) in Chromium with a stand-in for the Tauri backend.

Covers the folder and file buttons, About, the mobile search area and Back steps,
"MDict-RT" from other apps, the definition menu, tapping a word to look it up,
the spacing between dictionaries, folding the folders of the dictionary list, and which
dictionary opens first.
"""
import http.server

from playwright.sync_api import sync_playwright

from support import (NEW_DEFINITIONS, ROOT, Quiet, Results, entry_frame, mark_stale, serve, serve_folder, until,
                     wait_for)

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
            results.watch(page)
            page.goto(app + "index.html")
            # About is enabled once startup has opened the saved dictionaries, or found none.
            wait_for(page, "!document.getElementById('about-dictionaries').disabled")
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
            mark_stale(page)
            page.press("#dict-query", "Enter")
            wait_for(page, NEW_DEFINITIONS)

        # The first entry's frame, once its entry has loaded. Call it after waiting for the
        # lookup that made it (its headword shows).
        def current_frame(page):
            wait_for(page, "!!document.querySelector('.dict-frame')?.style.height")
            return page.locator(".dict-frame").first.element_handle().content_frame()

        settings_closed = "!document.getElementById('settings-dialog').open"

        # Saves Settings, then gives the saved settings time to reach the entry frames as a
        # message (nothing on the page shows that).
        def save_settings(page):
            page.click("text=Save settings")
            wait_for(page, settings_closed)
            page.wait_for_timeout(300)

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
        check("loading a folder shows the word prompt", until(page, lambda: "Type a word" in page.inner_text("#definitions")))
        check("the buttons move to Settings", page.evaluate(in_settings))
        page.click("#open-settings")
        check("Settings shows the folder", page.inner_text("#folder-label") == "/home/u/New")
        page.click("#check-updates")
        page.click('#settings-about ~ .settings-card [data-link="sponsor"]')
        check("About opens the latest release and the sponsor page", page.evaluate("linked") == ["releases", "sponsor"])
        page.click("#choose-files")
        check("Choose files opens the chosen files", until(page, lambda:
              page.evaluate("opened.at(-1)") == ["/d/a.mdx", "/d/b.mdx"] and page.evaluate(settings_closed)))
        wait_for(page, "!document.getElementById('about-dictionaries').disabled")

        look_up(page, "one")
        frame = entry_frame(page)
        frame.evaluate("""() => { const range = document.createRange();
            range.selectNodeContents(document.getElementById('first')); getSelection().addRange(range); }""")
        frame.click("#first", button="right")
        check("desktop shows its own menu for a selected word", until(page, lambda: page.is_visible("#definition-menu")
              and page.locator("#definition-menu button").all_inner_texts() == ["Look up", "Copy", "Select all"]))
        page.click("#definition-select-all")
        check("Select all selects the whole entry", until(page, lambda:
              frame.evaluate("getSelection().toString()").startswith("word")
              and "more text" in frame.evaluate("getSelection().toString()")))
        frame.evaluate("getSelection().removeAllRanges()")

        # With looks_up, waits for that word to open and says whether it did; without, a tap
        # that should do nothing: waits a moment and gives the word shown.
        def tap(selector, x=3, y=4, looks_up=None):
            frame.click(selector, position={"x": x, "y": y})
            if looks_up is not None:
                return until(page, lambda: headword(page) == looks_up)
            page.wait_for_timeout(400)
            return headword(page)

        check("tapping a word does nothing by default", tap("#tap") == "one")
        page.click("#open-settings")
        page.check("#settings-tap-lookup")
        save_settings(page)
        check("tapping a word looks it up", tap("#tap", looks_up="alpha"))
        frame = current_frame(page)
        width = frame.evaluate("(() => { const r = document.createRange(); r.selectNodeContents(tap); return r.getBoundingClientRect().width; })()")
        check("tapping the second word looks it up", tap("#tap", x=width - 3, looks_up="beta"))
        frame = current_frame(page)
        check("tapping blank space does nothing", tap("#tap", x=width + 60) == "beta")
        check("tapping an onclick control does nothing", tap("#toggle") == "beta"
              and frame.evaluate("toggle.title") == "opened")
        check("tapping something a script handles does nothing", tap("#scripted") == "beta"
              and frame.evaluate("scripted.title") == "ran")
        check("links still work", tap("#link", looks_up="linked"))
        frame = current_frame(page)
        frame.evaluate("document.body.style.zoom = 22 / 15")
        width = frame.evaluate("(() => { const r = document.createRange(); r.selectNodeContents(tap); return r.getBoundingClientRect().width; })()")
        check("tapping works with large text", tap("#tap", x=width - 3, looks_up="beta"))
        page.click("#open-settings")
        page.uncheck("#settings-tap-lookup")
        save_settings(page)
        frame = current_frame(page)
        check("turning it off stops it", tap("#tap") == "beta")
        look_up(page, "one")
        frame = entry_frame(page)
        page.keyboard.press("Escape")
        page.click("text=Expand all")
        measure_gap = lambda: page.evaluate("""(() => { const [a, b] = document.querySelectorAll('.dict-result');
            return b.getBoundingClientRect().top - a.getBoundingClientRect().bottom; })()""")
        until(page, lambda: measure_gap() == 8)
        gap = measure_gap()
        check(f"dictionaries are {gap}px apart", gap == 8)

        page.fill("#dict-query", "two")
        page.click("#dict-search")
        check("the search button looks up the word", until(page, lambda: headword(page) == "two"))

        # The word list shows 50 words at a time; ▲ and ▼ turn to the words before and after.
        page.fill("#dict-query", "w05")
        words = lambda: page.locator(".word").all_inner_texts()
        selected = lambda: page.inner_text(".word.selected")
        # Turns a page of the word list and waits for the new words.
        def more(button):
            before = words()
            page.click(button)
            until(page, lambda: words() != before)
        check("typing lists the words that start with it", until(page, lambda: words()[:1] == ["w0500"] and len(words()) == 50))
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
        until(page, lambda: words()[:1] == ["w0500"])
        page.keyboard.press("ArrowDown")
        page.keyboard.press("ArrowUp")
        check("Up from the first word shows the page before",
              until(page, lambda: selected() == "w0499" and words()[0] == "w0450"))
        check("and the path of the word looked up", until(page, lambda: page.locator("#index-path button").all_inner_texts()
              == ["All", "W0", "W04", "W049"]))
        page.fill("#dict-query", "w03")
        page.locator(".word", has_text="w0302").click()
        check("choosing a word puts it in the search box, selected, ready for a new word", until(page, lambda:
              headword(page) == "w0302" and page.evaluate("""(() => { const input = document.getElementById('dict-query');
                  return document.activeElement === input && input.value === 'w0302'
                    && input.selectionStart === 0 && input.selectionEnd === 5; })()""")))
        page.click("#dict-query")
        check("clicking into the search box edits it normally", page.evaluate("""(() => {
            const input = document.getElementById('dict-query'); return input.selectionStart === input.selectionEnd; })()"""))
        page.fill("#dict-query", "")

        # With an empty search box, the word index is groups to choose, deeper and deeper.
        groups = lambda: page.locator(".index-group span").all_inner_texts()
        path = lambda: page.locator("#index-path button").all_inner_texts()
        # Chooses a group and waits for the groups or words under it.
        def choose(label):
            before = (groups(), words(), path())
            page.locator(".index-group", has=page.locator(f"span:text-is('{label}')")).click()
            until(page, lambda: (groups(), words(), path()) != before)
        check("an empty search shows # and the first letters", until(page, lambda:
              page.is_visible("#index-groups") and not page.is_visible("#word-list") and groups() == ["#", "O", "T", "W"]))
        check("the path is hidden at the top", not page.is_visible("#index-path"))
        choose("W")
        check("a group with one group under it opens that one",
              until(page, lambda: groups()[:2] == ["W00", "W01"] and path() == ["All", "W0"]))
        choose("W05")
        choose("W050")
        check("a small group lists its words", until(page, lambda: page.is_visible("#word-list") and words()[:1] == ["w0500"]
              and path() == ["All", "W0", "W05", "W050"]))
        page.locator("#index-path button", has_text="W0").first.click()
        check("the path goes back up", until(page, lambda: groups()[:1] == ["W00"] and path() == ["All", "W0"]))
        page.locator("#index-path button", has_text="All").click()
        check("All goes back to the top",
              until(page, lambda: groups() == ["#", "O", "T", "W"] and not page.is_visible("#index-path")))
        choose("#")
        check("# holds the words that start with a digit or symbol", until(page, lambda: groups() == ["-", "1"]))
        # By default the dictionaries are named by their files: b.mdx is "b".
        check("Words from lists the dictionaries",
              page.locator("#index-dictionary option").all_inner_texts() == ["All dictionaries", "a", "b"])
        page.select_option("#index-dictionary", value="1")
        check("Words from shows the groups of one dictionary",
              until(page, lambda: groups() == ["T"] and not page.is_visible("#index-path")))
        page.fill("#dict-query", "t")
        check("typing shows the word list again",
              until(page, lambda: page.is_visible("#word-list") and not page.is_visible("#index-groups")))
        page.select_option("#index-dictionary", value="")
        look_up(page, "w0505")
        check("an open word shows the groups it is in", until(page, lambda: page.is_visible("#word-list")
              and path() == ["All", "W0", "W05", "W050"]))
        page.locator("#index-path button", has_text="W05").first.click()
        check("a step of its path shows that group", until(page, lambda: groups()[:1] == ["W050"]
              and page.is_visible("#index-groups")
              and page.input_value("#dict-query") == "w0505" and headword(page) == "w0505"))
        choose("W051")
        page.locator(".word", has_text="w0512").click()
        check("a word chosen there is looked up and shown in the search box", until(page, lambda:
              headword(page) == "w0512" and page.input_value("#dict-query") == "w0512" and page.is_visible("#word-list")))
        page.fill("#dict-query", "w07")
        check("typing leaves the groups", until(page, lambda: words()[:1] == ["w0700"] and not page.is_visible("#index-path")))
        page.fill("#dict-query", "")
        page.wait_for_timeout(400)

        # History: the words looked up, and removing them from Back and Forward too.
        recent = lambda: page.locator(".history-word").all_inner_texts()
        close_history = lambda: (page.click("#history-dialog .primary"), page.wait_for_timeout(200))
        step = page.click
        headword_is = lambda page, word: until(page, lambda: headword(page) == word)
        for word in ["one", "two", "three"]:
            look_up(page, word)
        page.click("#dict-recent")
        check("History lists the words looked up, newest first", until(page, lambda: recent()[:3] == ["three", "two", "one"]))
        check("the history is saved for the next start",
              until(page, lambda: (page.evaluate("window.savedHistory") or [])[-3:] == ["one", "two", "three"]))
        page.locator(".history-remove").nth(1).click()
        check("a word can be removed from it", recent()[:2] == ["three", "one"] and "two" not in recent())
        close_history()
        step("#dict-back")
        check("Back skips the removed word", headword_is(page, "one"))
        step("#dict-forward")
        check("and so does Forward", headword_is(page, "three"))
        page.click("#dict-recent")
        page.locator(".history-remove").first.click()
        close_history()
        check("after removing the word shown, Forward has nowhere to go", until(page, lambda: page.is_disabled("#dict-forward")))
        step("#dict-back")
        check("and Back goes to the word before it", headword_is(page, "one"))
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
        check("the pinned words are saved", until(page, lambda: page.evaluate("window.savedPinned") == ["one"]))
        page.click("#dict-recent")
        page.locator(".history-remove").first.click()
        check("removing a pinned word by hand empties it", recent() == [] and page.is_visible("#history-empty"))
        close_history()
        check("and the saved history too", until(page, lambda:
              page.evaluate("window.savedHistory") == [] and page.evaluate("window.savedPinned") == []))
        restarted = open_page(saved=True, history={"words": ["one", "two"], "pinned": ["three"]})
        check("a saved history comes back at the next start",
              until(restarted, lambda: restarted.is_enabled("#dict-back") and restarted.is_disabled("#dict-forward")))
        restarted.click("#dict-recent")
        check("with its pinned words, after the history", restarted.locator(".history-word").all_inner_texts() == ["two", "one", "three"])
        restarted.click("#history-dialog .primary")
        restarted.click("#dict-back")
        check("and Back opens its newest word", headword_is(restarted, "two"))
        restarted.close()

        # Mobile: the search area, Back, and words sent from other apps.
        page = open_page(mobile=True, saved=True, shared="zebra")
        hidden = lambda: page.evaluate("document.getElementById('tab-dictionary').classList.contains('reading-mode')")
        back = lambda: page.evaluate("window.mdictBack()")
        scroll = lambda y: (page.evaluate("y => document.getElementById('definitions').scrollTop = y", y),
                            page.wait_for_timeout(200))

        check("a word sent while starting is looked up", headword_is(page, "zebra"))
        check("the file button is hidden in the mobile app", page.evaluate("document.getElementById('choose-files').hidden"))
        look_up(page, "one")
        frame = entry_frame(page)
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
        mark_stale(page)
        check("Look up in the Android menu looks up page text after the selection is cleared",
              page.evaluate("window.mdictLookupSelection()") and wait_for(page, NEW_DEFINITIONS) and headword(page) == "one")
        frame = entry_frame(page)
        frame.evaluate("""() => { const range = document.createRange();
            range.selectNodeContents(document.getElementById('first')); getSelection().addRange(range); }""")
        page.wait_for_timeout(200)
        frame.evaluate("getSelection().removeAllRanges()")
        page.wait_for_timeout(200)
        check("Look up in the Android menu looks up entry text after the selection is cleared",
              page.evaluate("window.mdictLookupSelection()") and headword_is(page, "word"))
        check("with nothing selected since, it does nothing", page.evaluate("window.mdictLookupSelection()") is False)
        check("selections are reported for the system menu", page.evaluate("reported").count("word") >= 1
              and "one" in page.evaluate("reported"))
        frame = page.locator(".dict-frame").first.element_handle().content_frame()
        reveal_search(page)
        page.click("#show-mobile-definitions")
        page.evaluate("document.activeElement.blur()")
        page.click("#dict-query")
        check("tapping the search box shows the word index", until(page, lambda: page.is_visible("#word-index")))
        check("the search box clears the reported selection", until(page, lambda: page.evaluate("reported.at(-1)") == ""))
        page.click("#show-mobile-definitions")
        page.locator("#dict-query").press_sequentially("tw")
        check("typing shows the word index", until(page, lambda: page.is_visible("#word-index")))
        page.press("#dict-query", "Enter")
        check("a definition opens with the search area hidden", until(page, hidden))
        page.click("#show-word-index")
        check("the phone shows the path too",
              until(page, lambda: page.locator("#index-path button").all_inner_texts() == ["All", "T"]))
        page.click("#show-mobile-definitions")
        page.evaluate("document.activeElement.blur()")
        page.wait_for_timeout(800)

        check("the word index shows it", not hidden())
        scroll(600)
        check("scrolling down hides the search area", until(page, hidden))
        scroll(300)
        check("scrolling up part of the way keeps it hidden", hidden())
        scroll(0)
        check("scrolling back to the top keeps it hidden", hidden())
        # Looking up "tw" above replaced the entry frames.
        frame = current_frame(page)
        page.wait_for_timeout(100)
        frame.evaluate("parent.postMessage({ type: 'swipe', value: 1 }, '*')")
        check("pulling down once more at the top shows it", until(page, lambda: not hidden()))
        frame.evaluate("parent.postMessage({ type: 'lookup', value: 'two' }, '*')")
        check("a linked word hides it", until(page, lambda: headword(page) == "two" and hidden()))
        check("Back and Forward show beside Search while it is hidden",
              page.is_visible("#mobile-back") and page.is_visible("#mobile-forward")
              and page.is_enabled("#mobile-back"))
        frame = current_frame(page)
        frame.evaluate("parent.postMessage({ type: 'swipe', value: 1 }, '*')")
        check("swiping down at the top shows it", until(page, lambda: not hidden() and not page.is_visible("#mobile-back")))
        short = page.evaluate("(d => d.scrollHeight <= d.clientHeight + 1)(document.getElementById('definitions'))")
        frame.evaluate("parent.postMessage({ type: 'swipe', value: -1 }, '*')")
        # When the definition can scroll, the swipe should change nothing: a moment is enough.
        page.wait_for_timeout(300)
        check("swiping up hides it when the definition cannot scroll",
              until(page, lambda: hidden() == short, timeout=10000 if short else 0))
        mark_stale(page)
        frame.evaluate("parent.postMessage({ type: 'lookup', value: 'two' }, '*')")
        wait_for(page, NEW_DEFINITIONS)
        page.click("#show-mobile-search")
        check("Search shows it", until(page, lambda: not hidden()))
        check("Search is ready to type, with the word selected", until(page, lambda: page.evaluate("""(() => {
            const input = document.getElementById('dict-query');
            return document.activeElement === input && input.value.length > 0
              && input.selectionStart === 0 && input.selectionEnd === input.value.length; })()""")))
        page.click("#show-word-index")
        page.locator(".word", has_text="three").click()
        check("choosing from the word index hides it again", until(page, lambda: headword(page) == "three" and hidden()))
        check("MDict-RT from another app opens the word",
              page.evaluate("window.mdictExternalLookup('one')") and headword_is(page, "one"))

        page.click("#show-mobile-search")
        page.click("#show-word-index")
        check("Back from the word index leaves the app", back() is False and page.is_visible("#word-index"))
        page.click("#show-mobile-definitions")
        page.click("#open-settings")
        check("Back closes Settings", back() and not page.evaluate("document.getElementById('settings-dialog').open"))
        page.click("#about-dictionaries")
        wait_for(page, "document.querySelector('#definitions .app-credit') !== null")
        back()
        check("Back leaves About", headword_is(page, "one"))
        scroll(600)
        check("Back from a definition goes to the word search",
              back() and until(page, lambda: page.is_visible("#word-index") and not hidden()))
        check("ready to type a new word, with the old one selected", until(page, lambda: page.evaluate("""(() => {
            const input = document.getElementById('dict-query');
            return document.activeElement === input && input.value.length > 0
              && input.selectionStart === 0 && input.selectionEnd === input.value.length; })()""")))
        check("and then leaves the app", back() is False)
        look_up(page, "zzz")
        check("a word with no entry shows the search area", until(page, lambda: not hidden()))
        check("a word with no entry offers similar words",
              until(page, lambda: page.locator(".spelling-suggestions button").all_inner_texts() == ["zoo", "zap"]))
        page.click(".spelling-suggestions >> text=zap")
        check("choosing a similar word looks it up", headword_is(page, "zap"))
        page.close()

        # Dictionaries in two folders: folding them, and the dictionary opened first.
        page = open_page(folders=True)
        page.click("#choose-folder")
        until(page, lambda: "Type a word" in page.inner_text("#definitions"))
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
        check("the fold button folds every folder",
              until(page, lambda: page.evaluate(folders) == [False, False] and page.inner_text("#jump-fold") == "+"))
        page.click("#jump-fold")
        check("and unfolds them all", until(page, lambda: page.evaluate(folders) == [True, True]))
        check("the first dictionary opens first", page.evaluate(opened) == [True, False])
        page.click(".dict-result >> nth=1 >> .dict-title")
        page.wait_for_timeout(200)
        look_up(page, "three")
        check("by default the dictionary opened last opens for the next word", page.evaluate(opened) == [False, True])
        page.click("#open-settings")
        check("Settings lists the dictionaries to open first",
              page.locator("#settings-open-first option").all_inner_texts() == ["First dictionary", "a", "b"])
        check("the theme is teal and light by default",
              page.input_value("#settings-theme") == "teal-light"
              and page.evaluate("document.documentElement.dataset.color") == "teal")
        check("Settings offers each colour light and dark",
              len(page.locator("#settings-theme option").all()) == 10)
        page.select_option("#settings-theme", "purple-dark")
        page.click("text=Save settings")
        check("a chosen theme colours the page", until(page, lambda:
              page.evaluate("[document.documentElement.dataset.color, document.documentElement.dataset.theme]") == ["purple", "dark"]
              and page.evaluate("getComputedStyle(document.documentElement).getPropertyValue('--accent').trim()") == "#7c4ddb"))
        page.click("#open-settings")
        check("and Settings shows it next time", page.input_value("#settings-theme") == "purple-dark")
        page.select_option("#settings-theme", "teal-light")
        page.select_option("#settings-open-first", "German/b.mdx")
        page.uncheck("#settings-open-last")
        save_settings(page)
        page.click(".dict-result >> nth=0 >> .dict-title")
        page.wait_for_timeout(200)
        look_up(page, "two")
        check("the chosen dictionary opens first", page.evaluate(opened) == [False, True])
        page.click("#open-settings")
        page.select_option("#settings-open-first", "")
        page.check("#settings-open-last")
        save_settings(page)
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
        external = lambda word: (page.evaluate(f"window.mdictExternalLookup('{word}')"), headword_is(page, word))
        external("one")
        page.click("#mobile-dictionary-sheet")
        page.wait_for_timeout(300)
        page.click("#dictionary-sheet-list .jump-folder >> nth=0 >> summary")
        page.keyboard.press("Escape")
        page.wait_for_timeout(200)
        external("two")
        page.click("#mobile-dictionary-sheet")
        sheet_folders = "[...document.querySelectorAll('#dictionary-sheet-list .jump-folder')].map(folder => folder.open)"
        # The first folder (English) was folded above; the second (German) stays open.
        check("the phone sheet opens with a folder folded", until(page, lambda:
              page.evaluate("document.getElementById('dictionary-sheet').open")
              and page.evaluate(sheet_folders) == [False, True]
              and page.is_visible("#sheet-fold") and page.inner_text("#sheet-fold") == "−"))
        page.click("#sheet-fold")
        page.wait_for_timeout(200)
        check("folding all keeps the phone sheet open", page.evaluate("document.getElementById('dictionary-sheet').open"))

        browser.close()
    results.finish()


if __name__ == "__main__":
    main()
