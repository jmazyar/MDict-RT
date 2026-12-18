(() => {
  const web = window.mdictWeb;
  const tauri = window.__TAURI__;
  const call = (...args) => web ? web.invoke(...args) : tauri.core.invoke(...args);
  // The browser backend reads resources from the user-selected files in a worker.
  const resourceBase = web ? new URL("./", document.baseURI).href : tauri.core.convertFileSrc("", "mdict");

  const input = document.getElementById("dict-query");
  const searchForm = document.getElementById("dict-search-form");
  const dictionaryPanel = document.getElementById("tab-dictionary");
  const wordList = document.getElementById("word-list");
  const wordIndex = document.getElementById("word-index");
  const indexTools = document.getElementById("index-tools");
  const indexDictionary = document.getElementById("index-dictionary");
  const indexPath = document.getElementById("index-path");
  const indexGroups = document.getElementById("index-groups");
  const definitions = document.getElementById("definitions");
  const folderLabel = document.getElementById("folder-label");
  const statusElement = document.getElementById("dict-status");
  const backButton = document.getElementById("dict-back");
  const forwardButton = document.getElementById("dict-forward");
  const chooseFilesButton = document.getElementById("choose-files");
  const libraryControls = document.getElementById("library-controls");
  const settingsLibrary = document.getElementById("settings-library");
  const librarySummary = document.getElementById("library-summary");
  const chooseButton = document.getElementById("choose-folder");
  const showIndex = document.getElementById("show-word-index");
  const showDefinitions = document.getElementById("show-mobile-definitions");
  const mobileJump = document.getElementById("mobile-dictionary-jump");
  let mobile = false;
  const aboutButton = document.getElementById("about-dictionaries");
  const settingsButton = document.getElementById("open-settings");
  const expandButton = document.getElementById("expand-dictionaries");
  const collapseButton = document.getElementById("collapse-dictionaries");
  const settingsDialog = document.getElementById("settings-dialog");
  const settingsTheme = document.getElementById("settings-theme");
  const settingsTextSize = document.getElementById("settings-text-size");
  const settingsDictionaryName = document.getElementById("settings-dictionary-name");
  const orderSort = document.getElementById("dictionary-order-sort");
  const settingsOrder = document.getElementById("dictionary-order-settings");
  const orderList = document.getElementById("dictionary-order-list");
  const moveUpButton = document.getElementById("dictionary-order-up");
  const moveDownButton = document.getElementById("dictionary-order-down");

  const SUGGESTION_LIMIT = 200;
  // Words added to the word index each time it is scrolled near either end.
  const INDEX_PAGE = 100;
  // A word group with at most this many words lists them instead of smaller groups.
  const GROUP_WORDS = 60;
  // More first letters than this, as in Chinese, and the index stays a plain list.
  const MAX_LETTER_GROUPS = 80;
  const dictionaryJumps = document.getElementById("dictionary-jumps");
  const dictionaryBody = document.querySelector(".dict-body");
  const indexDivider = document.getElementById("index-divider");
  const dictionariesDivider = document.getElementById("dictionaries-divider");
  const jumpList = document.getElementById("dictionary-jump-list");
  const entryFrames = new Map();
  const pageSections = [];
  const selectionMenu = document.getElementById("definition-menu");
  const lookupSelection = document.getElementById("definition-lookup");
  const copySelection = document.getElementById("definition-copy");
  const selectAllText = document.getElementById("definition-select-all");
  const settingsTapLookup = document.getElementById("settings-tap-lookup");
  // The mobile app uses the system text selection menu; MDict-RT adds "Look up" to it.
  const systemMenu = () => mobile && !web;
  // The newest selected text, here or in an entry. Android's "Look up" uses it, because
  // the selection can already be cleared when the menu item runs.
  let lastSelection = null;
  let selectedText = "";
  let menuSource = null;

  let library = null;
  let currentPage = null;
  let expandAll = false;
  let showingAbout = false;
  let currentFolder = null;
  let suggestions = [];
  // The dictionary the word index lists ("Words from"), or null for all of them.
  let indexFilter = null;
  // The chosen word groups, from the top: { prefix, words }, where words means it lists its words.
  let groupPath = [];
  // True while the groups chosen from the path are shown, though the search box has a word.
  let browseGroups = false;
  let pathRequest = 0;
  // The path of each word shown, by dictionary filter and word.
  const wordPaths = new Map();
  let selectedIndex = -1;
  let suggestTimer;
  let suggestRequest = 0;
  let lookupRequest = 0;
  const history = [];
  let historyIndex = -1;
  const audio = new Audio();
  let appearance = { dark: false, text_size: 15, show_filenames: true, tap_lookup: false };
  const compareNames = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" }).compare;
  const filename = file => file.split(/[\\/]/).pop();
  const dictionaryFilename = file => filename(file).replace(/\.mdx$/i, "");
  const comparePaths = (left, right) => compareNames(left.replaceAll("\\", "/"), right.replaceAll("\\", "/"));

  function sendAppearance(frame) {
    const value = { ...appearance, native_menu: systemMenu() };
    frame.contentWindow?.postMessage({ type: "appearance", value }, "*");
  }

  function applyAppearance(value) {
    appearance = {
      dark: value?.dark === true,
      text_size: [13, 15, 18, 22].includes(value?.text_size) ? value.text_size : 15,
      show_filenames: value?.show_filenames !== false,
      tap_lookup: value?.tap_lookup === true,
    };
    document.documentElement.dataset.theme = appearance.dark ? "dark" : "light";
    document.documentElement.style.setProperty("--reading-text-size", `${appearance.text_size}px`);
    for (const page of pageSections) {
      updateDefinitionLabel(page);
      sendAppearance(page.frame);
    }
    if (library) fillIndexDictionaries();
  }

  // ---------------------------------------------------------------- library

  function setStatus(text, title = "") {
    statusElement.textContent = text;
    statusElement.title = title;
  }

  function messageButton(text, command, primary) {
    const button = document.createElement("button");
    button.type = "button";
    if (primary) button.className = "primary";
    button.textContent = text;
    button.addEventListener("click", () => chooseLibrary(command));
    return button;
  }

  function showMessage(title, body, withButtons = false) {
    const box = document.createElement("div");
    box.className = "placeholder";
    const heading = document.createElement("h2");
    heading.textContent = title;
    box.appendChild(heading);
    for (const line of [].concat(body)) {
      const paragraph = document.createElement("p");
      paragraph.textContent = line;
      box.appendChild(paragraph);
    }
    if (withButtons) {
      // Browsers that cannot pick folders, and the mobile app, offer only one kind of picker.
      const filesOnly = web && chooseFilesButton.hidden;
      box.append(messageButton(filesOnly ? "Choose dictionary files…" : "Choose dictionary folder…", "choose_folder", true));
      if (!chooseFilesButton.hidden) box.append(messageButton("Choose files…", "choose_files"));
    }
    resetDefinitions();
    setReadingMode(false);
    definitions.appendChild(box);
    return box;
  }

  let lastDefinitionScroll = 0;
  let scrollDistance = 0;

  function setReadingMode(enabled) {
    dictionaryPanel.classList.toggle("reading-mode", enabled);
    lastDefinitionScroll = definitions.scrollTop;
    scrollDistance = 0;
  }

  // Scrolling only hides the search area. Search, the word index, or Back shows it again.
  definitions.addEventListener("scroll", () => {
    const position = Math.max(0, definitions.scrollTop);
    const change = position - lastDefinitionScroll;
    lastDefinitionScroll = position;
    if (!mobile || !currentPage || !change) return;

    scrollDistance = change > 0 ? scrollDistance + change : 0;
    if (!dictionaryPanel.classList.contains("reading-mode") && scrollDistance > 36 && position > 48
      && !dictionaryPanel.querySelector(".topbar :focus")) setReadingMode(true);
  }, { passive: true });

  document.getElementById("show-mobile-search").addEventListener("click", () => {
    setReadingMode(false);
    input.focus();
  });

  function showMobileIndex(visible) {
    if (!mobile) return;
    if (visible) setReadingMode(false);
    dictionaryBody.classList.toggle("show-word-index", visible);
    showIndex.setAttribute("aria-pressed", String(visible));
    showDefinitions.setAttribute("aria-pressed", String(!visible));
  }

  // Called by the Android back gesture and the iOS left-edge swipe.
  // Returning false leaves the app on Android and does nothing on iOS.
  window.mdictBack = () => {
    if (!selectionMenu.hidden) closeSelectionMenu();
    else if (settingsDialog.open) settingsDialog.close();
    else if (showingAbout) {
      if (historyIndex >= 0) goHistory(0);
      else {
        showingAbout = false;
        showWelcome();
      }
    }
    // From a definition, Back returns to the word search, ready to type; from there it
    // leaves the app.
    else if (historyIndex >= 0 && !dictionaryBody.classList.contains("show-word-index")) {
      showMobileIndex(true);
      focusSearch();
    } else return false;
    return true;
  };

  // Focuses the search box with its word selected, so typing replaces it. In the app the focus
  // goes through the native view, which opens the keyboard.
  function focusSearch() {
    const focused = () => {
      if (document.activeElement !== input) input.focus();
      input.select();
    };
    if (web) focused();
    else call("focus_startup_lookup", { always: true }).then(focused, focused);
  }

  // Android calls this for "MDict-RT" in a text selection menu or the Share menu.
  window.mdictExternalLookup = word => {
    if (!library?.dictionaries.length || typeof word !== "string" || !word.trim()) return false;
    if (settingsDialog.open) settingsDialog.close();
    closeSelectionMenu();
    lookup(word);
    return true;
  };

  // The folder and file buttons are only prominent until there are dictionaries to use.
  function placeLibraryControls() {
    const loaded = Boolean(library?.dictionaries.length);
    settingsLibrary.hidden = !loaded;
    (loaded ? settingsLibrary.querySelector(".settings-library") : dictionaryPanel.querySelector(".topbar"))
      .append(libraryControls);
    libraryControls.hidden = false;
  }

  function setChoosing(busy) {
    chooseButton.disabled = chooseFilesButton.disabled = busy;
  }

  // Desktop returns an array of paths for individual files. Everything else is one name.
  async function chooseLibrary(command) {
    if (chooseButton.disabled) return;
    if (settingsDialog.open) settingsDialog.close();
    setChoosing(true);
    const previousStatus = statusElement.textContent;
    const previousDetails = statusElement.title;
    try {
      if (mobile || web) {
        setStatus("Loading dictionaries…", web ? "" : "Copying a large folder may take a while.");
      }
      const source = await call(command);
      if (source?.length) await openLibrary(source);
      else setStatus(previousStatus, previousDetails);
    } catch (error) {
      setStatus(previousStatus, previousDetails);
      showMessage("Could not open the dictionaries", String(error), true);
    } finally {
      setChoosing(false);
    }
  }

  async function openLibrary(source) {
    const files = Array.isArray(source) ? source : null;
    const folder = files ? "Selected files" : source;
    ++lookupRequest;
    const previousLibrary = library;
    if (!library?.dictionaries.length) showingAbout = false;
    library = null;
    updateSuggestions();
    setChoosing(true);
    aboutButton.disabled = true;
    setStatus("Loading dictionaries…");
    showMessage("Loading dictionaries…", "Large dictionaries can take a few seconds to index.");
    try {
      library = files ? await call("open_files", { paths: files }) : await call("open_folder", { path: folder });
      currentFolder = folder;
      folderLabel.textContent = mobile ? "On this device" : files?.length === 1 ? files[0] : folder;
      folderLabel.title = mobile ? "" : files?.join("\n") ?? folder;
      audio.pause();
      for (const url of blobUrls.values()) url.then(URL.revokeObjectURL, () => {});
      blobUrls.clear();
      applyDictionaryOrder(library.dictionary_order);
      indexFilter = null;
      groupPath = [];
      wordPaths.clear();
      fillIndexDictionaries();
      const count = library.dictionaries.length;
      const titles = library.dictionaries
        .map(d => `${d.title} — ${d.entries.toLocaleString()} entries` +
          (d.resource_files ? ` (+${d.resource_files} .mdd)` : ""))
        .join("\n");
      librarySummary.textContent = `${count} dictionar${count === 1 ? "y" : "ies"} loaded`;
      librarySummary.title = titles;
      const problems = library.errors.length;
      setStatus(
        problems ? `${problems} problem${problems === 1 ? "" : "s"} while loading dictionaries` : "",
        library.errors.join("\n\n")
      );
      if (!count) {
        showMessage(
          "No dictionaries found",
          [mobile && !web ? "The copied folder contains no readable .mdx dictionaries." : `No .mdx files were found in “${folder}” or its sub-folders.`, ...library.errors],
          true
        );
      } else if (showingAbout) {
        showAbout();
      } else if (input.value.trim()) {
        lookup(input.value.trim());
      } else {
        showWelcome();
      }
      updateSuggestions();
    } catch (error) {
      library = previousLibrary;
      updateSuggestions();
      setStatus("");
      showMessage("Could not open the dictionaries", String(error), true);
    } finally {
      setChoosing(false);
      aboutButton.disabled = false;
      placeLibraryControls();
    }
  }

  function showWelcome() {
    if (!library?.dictionaries.length) {
      showMessage(
        "Welcome to MDict-RT",
        [
          web ? "Choose a folder, or select .mdx files together with their matching .mdd files."
            : mobile ? "Choose the folder that holds your MDict dictionaries."
              : "Choose the folder that holds your MDict dictionaries, or pick individual .mdx files.",
          web ? "Your dictionary files stay in this browser and are never uploaded." : `Every .mdx file in the folder and its sub-folders is loaded. Matching .mdd resource files (images, sounds, styles) are ${mobile ? "included" : "found automatically either way"}.`,
        ],
        true
      );
      return;
    }
    const lines = library.dictionaries.map(d => `• ${d.title} (${d.entries.toLocaleString()} entries)`);
    const missing = library.missing_resources ?? [];
    if (missing.length) {
      lines.push(`No .mdd files were selected for ${missing.join(", ")}. If you have them, add them now for images and sounds. Your browser can only read the files you select.`);
    }
    const box = showMessage("Type a word to look it up", lines);
    if (missing.length) box.append(messageButton("Add .mdd files…", "choose_files"));
  }

  function showAbout() {
    ++lookupRequest;
    showingAbout = true;
    const pages = (library?.dictionaries ?? []).map(({ id, title }) => ({ dict_id: id, title }));
    renderPages("About dictionaries", pages, "about");
  }

  // "Words from": the word index of every dictionary, or of only one.
  function fillIndexDictionaries() {
    const dictionaries = library?.dictionaries ?? [];
    indexDictionary.replaceChildren(new Option("All dictionaries", ""), ...dictionaries.map(dictionary =>
      new Option(appearance.show_filenames ? dictionaryFilename(dictionary.file) : dictionary.title, String(dictionary.id))));
    indexDictionary.value = indexFilter === null ? "" : String(indexFilter);
    indexDictionary.hidden = dictionaries.length < 2;
    indexTools.hidden = indexDictionary.hidden && indexPath.hidden;
  }
  indexDictionary.addEventListener("change", () => {
    indexFilter = indexDictionary.value === "" ? null : Number(indexDictionary.value);
    groupPath = [];
    updateSuggestions();
  });

  function applyDictionaryOrder(files) {
    const ranks = new Map(files.map((file, index) => [file, index]));
    const rank = dictionary => ranks.get(dictionary.file) ?? files.length;
    library.dictionaries.sort((a, b) => rank(a) - rank(b) || comparePaths(a.file, b.file));
  }

  function updateOrderButtons() {
    const index = orderList.selectedIndex;
    moveUpButton.disabled = index <= 0;
    moveDownButton.disabled = index < 0 || index >= orderList.length - 1;
  }

  function moveDictionary(delta) {
    const option = orderList.selectedOptions[0];
    const neighbor = orderList.options[orderList.selectedIndex + delta];
    if (!option || !neighbor) return;
    orderList.insertBefore(delta < 0 ? option : neighbor, delta < 0 ? neighbor : option);
    option.selected = true;
    orderSort.value = "";
    updateOrderButtons();
  }

  // ------------------------------------------------------------ suggestions

  async function updateSuggestions() {
    const prefix = input.value.trim();
    const request = ++suggestRequest;
    if (!library) {
      renderSuggestions([]);
      return;
    }
    // An empty search box, or a step chosen in the path, shows the word groups. Typing
    // leaves them.
    if (!showingGroups()) groupPath = [];
    else if (await showIndexGroups(request)) return;
    const words = await call("suggest_words", { prefix, limit: SUGGESTION_LIMIT, dictionary: indexFilter })
      .catch(() => []);
    if (request === suggestRequest && prefix === input.value.trim()) renderSuggestions(words, prefix);
  }

  // ------------------------------------------------------------ word groups

  // With an empty search box, the word index starts as groups: # for words that start with a
  // digit or symbol, then the letters. Choosing a group shows the groups under it, such as
  // Aa, Ab, …, until a group is small enough to list its words.
  function showingGroups() {
    return browseGroups || !input.value.trim();
  }
  const isLetter = text => /^\p{L}/u.test(text);
  const fetchGroups = prefix => call("index_groups", { prefix, dictionary: indexFilter }).catch(() => []);

  function enterGroup([prefix, count]) {
    groupPath.push({ prefix, words: prefix !== "#" && count <= GROUP_WORDS });
  }

  // Shows the groups, or the words, at the end of groupPath. False means the index has too
  // many first letters for groups and should be a plain list.
  async function showIndexGroups(request) {
    for (;;) {
      const current = groupPath.at(-1);
      if (current?.words) {
        const words = await call("suggest_words",
          { prefix: current.prefix, limit: SUGGESTION_LIMIT, dictionary: indexFilter }).catch(() => []);
        if (request === suggestRequest) renderSuggestions(words, current.prefix);
        return true;
      }
      const prefix = current?.prefix ?? "";
      let groups = await fetchGroups(prefix === "#" ? "" : prefix);
      if (request !== suggestRequest) return true;
      if (!prefix && !groups.length) return false;
      if (!prefix) {
        const letters = groups.filter(([group]) => isLetter(group));
        if (letters.length > MAX_LETTER_GROUPS) return false;
        const symbols = groups.reduce((sum, [group, count]) => isLetter(group) ? sum : sum + count, 0);
        groups = symbols ? [["#", symbols], ...letters] : letters;
      } else if (prefix === "#") {
        groups = groups.filter(([group]) => !isLetter(group));
      }
      // A group with only one group under it opens that one in its place.
      if (current && groups.length === 1 && groups[0][0] !== prefix) {
        groupPath.pop();
        enterGroup(groups[0]);
        continue;
      }
      renderGroups(groups, prefix);
      return true;
    }
  }

  // "ab" is shown as "Ab", and a space as "␣".
  function groupLabel(prefix) {
    const [first = "", ...rest] = prefix;
    return first.toLocaleUpperCase() + rest.join("").replaceAll(" ", "␣");
  }

  function renderGroups(groups, current) {
    suggestions = [];
    selectedIndex = -1;
    indexEdges.disconnect();
    wordList.replaceChildren();
    wordList.hidden = true;
    indexGroups.hidden = false;
    indexGroups.replaceChildren(...groups.map(([prefix, count]) => {
      const button = document.createElement("button");
      button.type = "button";
      if (prefix === current) {
        // The word that is the group's name itself, such as "ab" among Aba, Abb, ….
        button.className = "index-group index-word";
        button.textContent = prefix;
        button.addEventListener("click", () => {
          if (mobile) setReadingMode(true);
          if (browseGroups) input.value = prefix;
          lookup(prefix, { keepInput: true });
        });
        return button;
      }
      button.className = "index-group";
      const name = document.createElement("span");
      name.textContent = groupLabel(prefix);
      const size = document.createElement("small");
      size.textContent = count.toLocaleString();
      button.title = `${count.toLocaleString()} word${count === 1 ? "" : "s"}`;
      button.append(name, size);
      button.addEventListener("click", () => {
        enterGroup([prefix, count]);
        updateSuggestions();
      });
      return button;
    }));
    indexGroups.scrollTop = 0;
    renderIndexPath();
  }

  // A path above the index shows the chosen groups, All › A › Ab, to go back up. With a word
  // in the search box, it shows the groups the word is in instead.
  async function renderIndexPath() {
    const request = ++pathRequest;
    const groups = showingGroups();
    const steps = groups ? (groupPath.length ? groupPath : null) : await wordPath(input.value.trim());
    if (request !== pathRequest) return;
    indexPath.hidden = !steps;
    indexTools.hidden = indexDictionary.hidden && indexPath.hidden;
    if (!steps) return;
    const labels = ["All", ...steps.map(({ prefix }) => groupLabel(prefix))];
    indexPath.replaceChildren(...labels.map((label, depth) => {
      const step = document.createElement("button");
      step.type = "button";
      step.textContent = label;
      // The last step of the chosen groups is the one shown. A word's steps all open groups.
      if (groups && depth === labels.length - 1) step.setAttribute("aria-current", "true");
      else step.addEventListener("click", () => openGroups(steps.slice(0, depth)));
      return step;
    }));
  }

  // Shows the groups at the end of `path` in the word index, keeping the word that is open.
  function openGroups(path) {
    groupPath = path.slice();
    browseGroups = Boolean(input.value.trim());
    updateSuggestions();
  }

  // The steps from the top groups to the group that holds `word`, as the groups show them;
  // null when the index has no groups.
  async function wordPath(word) {
    const key = word.toLowerCase();
    const cached = `${indexFilter}\n${key}`;
    if (wordPaths.has(cached)) return wordPaths.get(cached);
    let groups = await fetchGroups("");
    let steps = null;
    if (groups.length && groups.filter(([group]) => isLetter(group)).length <= MAX_LETTER_GROUPS) {
      steps = isLetter(key) ? [] : [{ prefix: "#", words: false }];
      for (;;) {
        const prefix = steps.at(-1)?.prefix ?? "";
        const level = prefix === "#" ? groups.filter(([group]) => !isLetter(group)) : groups;
        const child = level.find(([group]) => group !== prefix && key.startsWith(group));
        if (!child) break;
        // As in the groups, a group with only one group under it is replaced by that one.
        if (steps.length && level.length === 1) steps.pop();
        steps.push({ prefix: child[0], words: child[1] <= GROUP_WORDS });
        if (steps.at(-1).words) break;
        groups = await fetchGroups(child[0]);
      }
    }
    if (wordPaths.size > 200) wordPaths.clear();
    wordPaths.set(cached, steps);
    return steps;
  }

  function clearSearch() {
    clearTimeout(suggestTimer);
    browseGroups = false;
    input.value = "";
    updateSuggestions();
  }

  function wordButton(word) {
    const item = document.createElement("button");
    item.type = "button";
    item.className = "word";
    // The inner span shortens long words with "…"; the button itself must not clip,
    // so that a letter heading can sit above it.
    const text = document.createElement("span");
    text.textContent = word;
    item.append(text);
    return item;
  }

  // Groups the word index under letter headings: "A", "B", … and "#" for words starting
  // with a digit or symbol. Accents are ignored, so "Éclair" is under "E".
  function letterOf(word) {
    const [first = ""] = word.trim().normalize("NFD");
    return /\p{L}/u.test(first) ? first.toLocaleUpperCase() : "#";
  }

  function markLetters() {
    let previous = null;
    for (const item of wordList.children) {
      const letter = letterOf(item.textContent);
      if (letter !== previous) item.dataset.letter = letter;
      else delete item.dataset.letter;
      previous = letter;
    }
  }

  // Changes the list without moving the words on screen: the anchor word stays where it is.
  function keepInPlace(anchor, change) {
    const before = anchor?.getBoundingClientRect().top;
    change();
    markLetters();
    if (anchor?.isConnected) wordList.scrollTop += anchor.getBoundingClientRect().top - before;
  }

  function renderSuggestions(words, prefix = "") {
    suggestions = words;
    selectedIndex = -1;
    firstMatch = 0;
    // Without a search, the index starts at its first word. With one, the words before the
    // matches are added once the list is touched or scrolled, not on every keystroke.
    indexStart = true;
    canGoBack = Boolean(prefix);
    indexEnd = !prefix && words.length < SUGGESTION_LIMIT;
    wordList.hidden = false;
    indexGroups.hidden = true;
    renderIndexPath();
    wordList.replaceChildren(...words.map(wordButton));
    markLetters();
    wordList.scrollTop = 0;
    watchIndexEdges();
  }

  // The word index is a window on the whole index: scrolling near either end adds the
  // neighbouring words, like turning the pages of a printed dictionary. Words far from
  // view are removed again, so the list stays small.
  const INDEX_MAX = 600;
  let indexStart = true;
  let indexEnd = true;
  let canGoBack = false;
  // The search whose words are being added, if any.
  let indexLoading = 0;
  // Position of the first search match, after words added before it.
  let firstMatch = 0;
  const indexEdges = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;
      if (entry.target === wordList.firstElementChild && !indexStart) extendIndex(false);
      else if (entry.target === wordList.lastElementChild && !indexEnd) extendIndex(true);
    }
  }, { root: wordList, rootMargin: "400px 0px" });

  function watchIndexEdges() {
    indexEdges.disconnect();
    if (wordList.firstElementChild) indexEdges.observe(wordList.firstElementChild);
    if (wordList.lastElementChild) indexEdges.observe(wordList.lastElementChild);
  }

  function allowGoingBack() {
    if (!canGoBack) return;
    canGoBack = false;
    indexStart = false;
    watchIndexEdges();
  }
  for (const type of ["wheel", "touchstart", "pointerdown"]) {
    wordList.addEventListener(type, allowGoingBack, { passive: true });
  }

  async function extendIndex(forward) {
    const request = suggestRequest;
    if (indexLoading === request || !suggestions.length) return;
    indexLoading = request;
    const from = forward ? suggestions[suggestions.length - 1] : suggestions[0];
    const words = await call("browse_words", { from, forward, limit: INDEX_PAGE, dictionary: indexFilter })
      .catch(() => null);
    if (indexLoading === request) indexLoading = 0;
    // A failed request is tried again when the edge next comes into view.
    if (request !== suggestRequest || !words) return;
    if (words.length < INDEX_PAGE) {
      if (forward) indexEnd = true;
      else indexStart = true;
    }
    if (forward) {
      suggestions.push(...words);
      wordList.append(...words.map(wordButton));
      markLetters();
      trimIndex(true);
    } else if (words.length) {
      // Keep the words on screen in place while earlier ones are added above them.
      keepInPlace(wordList.firstElementChild, () => {
        suggestions.unshift(...words);
        wordList.prepend(...words.map(wordButton));
      });
      firstMatch += words.length;
      if (selectedIndex >= 0) selectedIndex += words.length;
      trimIndex(false);
    }
    // Observing again also reports an edge that came into view during the request.
    watchIndexEdges();
  }

  // Removes words beyond INDEX_MAX from the end away from the one just extended.
  function trimIndex(fromStart) {
    const excess = wordList.children.length - INDEX_MAX;
    if (excess <= 0) return;
    if (fromStart) {
      keepInPlace(wordList.children[excess], () => {
        for (let i = 0; i < excess; i++) wordList.firstElementChild.remove();
      });
      suggestions.splice(0, excess);
      firstMatch -= excess;
      selectedIndex = selectedIndex >= excess ? selectedIndex - excess : -1;
      indexStart = false;
    } else {
      for (let i = 0; i < excess; i++) wordList.lastElementChild.remove();
      markLetters();
      suggestions.length = INDEX_MAX;
      if (selectedIndex >= INDEX_MAX) selectedIndex = -1;
      indexEnd = false;
    }
  }

  wordList.addEventListener("click", event => {
    const item = event.target.closest(".word");
    const index = item ? Array.prototype.indexOf.call(wordList.children, item) : -1;
    if (index < 0) return;
    select(index);
    if (mobile) setReadingMode(true);
    // While groups from the path are shown, the search box follows the chosen word.
    if (browseGroups) input.value = suggestions[index];
    lookup(suggestions[index], { keepInput: true });
  });

  function select(index) {
    const items = wordList.children;
    if (selectedIndex >= 0 && items[selectedIndex]) items[selectedIndex].classList.remove("selected");
    selectedIndex = index;
    if (items[index]) {
      items[index].classList.add("selected");
      items[index].scrollIntoView({ block: "nearest" });
    }
  }

  // Holding an arrow key moves through the list at once and looks up where it stops.
  let moveTimer;
  function moveSelection(delta) {
    if (!suggestions.length) return;
    if (selectedIndex === 0 && delta < 0) allowGoingBack();
    const last = suggestions.length - 1;
    const next = selectedIndex < 0 ? Math.max(0, Math.min(last, firstMatch))
      : Math.max(0, Math.min(last, selectedIndex + delta));
    select(next);
    const word = suggestions[next];
    clearTimeout(moveTimer);
    moveTimer = setTimeout(() => lookup(word, { keepInput: true }), 120);
  }

  // ----------------------------------------------------------------- lookup

  async function lookup(word, { record = true, keepInput = false } = {}) {
    clearTimeout(moveTimer);
    word = word.trim();
    if (!word) return;
    if (!library) {
      showMessage("No dictionaries loaded", "Choose your .mdx files, or the folder that contains them, first.", true);
      return;
    }
    showingAbout = false;
    showMobileIndex(false);
    if (!keepInput && input.value.trim() !== word) {
      browseGroups = false;
      input.value = word;
      updateSuggestions();
    }
    if (record) {
      history.splice(historyIndex + 1);
      if (history[history.length - 1] !== word) history.push(word);
      historyIndex = history.length - 1;
    }
    updateHistoryButtons();

    const request = ++lookupRequest;
    try {
      let results = await call("lookup_word", { word });
      if (request !== lookupRequest) return;

      // Resolve the fallback against the requested word, even if the index
      // still shows results for an empty or earlier search.
      if (!results.length) {
        const [fallback] = await call("suggest_words", { prefix: word, limit: 1 });
        if (request !== lookupRequest) return;
        if (fallback && fallback !== word) {
          results = await call("lookup_word", { word: fallback });
          if (request !== lookupRequest) return;
          if (results.length) {
            if (suggestions[firstMatch] === fallback) select(firstMatch);
            renderDefinitions(fallback, results);
            return;
          }
        }
      }
      renderDefinitions(word, results);
    } catch (error) {
      // An unreadable or removed dictionary file must not leave the previous word on screen.
      if (request === lookupRequest) showMessage(`Could not look up “${word}”`, String(error));
    }
  }

  function updateHistoryButtons() {
    backButton.disabled = historyIndex <= 0;
    forwardButton.disabled = historyIndex >= history.length - 1;
  }

  function goHistory(delta) {
    const index = historyIndex + delta;
    if (index < 0 || index >= history.length) return;
    historyIndex = index;
    lookup(history[index], { record: false });
  }

  // -------------------------------------------------------------- rendering

  function showDictionaryJumps(visible) {
    dictionaryJumps.hidden = dictionariesDivider.hidden = !visible;
    dictionaryBody.classList.toggle("has-dictionary-jumps", visible);
  }

  function resetDefinitions() {
    closeSelectionMenu();
    definitions.replaceChildren();
    definitions.scrollTop = 0;
    entryFrames.clear();
    pageSections.length = 0;
    currentPage = null;
    expandButton.disabled = collapseButton.disabled = true;
    jumpList.replaceChildren();
    mobileJump.replaceChildren(new Option("Jump to dictionary…", ""));
    mobileJump.hidden = true;
    showDictionaryJumps(false);
  }

  function renderDefinitions(word, results) {
    if (!results.length) {
      const box = showMessage(`No entry for “${word}”`, "Check the spelling or pick a word from the list.");
      call("similar_words", { word, limit: 8 }).then(words => {
        if (!box.isConnected || !Array.isArray(words) || !words.length) return;
        box.querySelector("p").textContent = "Did you mean:";
        const list = document.createElement("div");
        list.className = "spelling-suggestions";
        for (const suggestion of words) {
          const button = document.createElement("button");
          button.type = "button";
          button.textContent = suggestion;
          button.addEventListener("click", () => lookup(suggestion));
          list.append(button);
        }
        box.append(list);
      }).catch(() => {});
      return;
    }
    renderPages(word, results, `entry=${encodeURIComponent(word)}`);
  }

  function updateDefinitionLabel({ query, dictionary, label, frame }) {
    const name = query !== "about" && appearance.show_filenames
      ? dictionaryFilename(dictionary.file) : dictionary.title;
    label.nodeValue = name;
    frame.title = name;
  }

  function renderPages(title, results, query) {
    resetDefinitions();
    currentPage = { title, results, query };
    showMobileIndex(false);
    if (query === "about") {
      const credit = document.createElement("p");
      credit.className = "app-credit";
      credit.textContent = `MDict-RT is an .mdx/.mdd dictionary tool built with Rust and ${web ? "WebAssembly" : "Tauri v2"} by Javad Mazyar.`;
      definitions.appendChild(credit);
    }
    const heading = document.createElement("h1");
    heading.className = "headword";
    heading.textContent = title;
    definitions.appendChild(heading);

    // Without dictionaries, About shows only the credit.
    if (!results.length) return;
    showDictionaryJumps(true);
    expandButton.disabled = collapseButton.disabled = false;
    const resultsByDictionary = new Map(results.map(result => [result.dict_id, result]));
    // While the word index shows one dictionary, its entry is the one opened.
    const opensFirst = query !== "about" && resultsByDictionary.has(indexFilter) ? indexFilter : null;
    for (const dictionary of library.dictionaries) {
      const result = resultsByDictionary.get(dictionary.id);
      if (!result) continue;
      const section = document.createElement("section");
      section.className = "dict-result";

      const header = document.createElement("button");
      header.type = "button";
      header.className = "dict-title";
      const label = document.createTextNode("");
      header.appendChild(label);
      header.title = "Collapse or expand";
      if (query === "about" && dictionary.icon) {
        const icon = document.createElement("img");
        icon.alt = "";
        icon.addEventListener("error", () => {
          icon.remove();
          header.classList.remove("with-icon");
        }, { once: true });
        if (web) {
          web.getResource(dictionary.id, dictionary.icon).then(blob => {
            if (!blob || !icon.isConnected) return;
            const url = URL.createObjectURL(blob);
            for (const event of ["load", "error"]) {
              icon.addEventListener(event, () => URL.revokeObjectURL(url), { once: true });
            }
            icon.src = url;
          }).catch(() => icon.remove());
        } else {
          icon.src = resourceUrl(dictionary.id, dictionary.icon);
        }
        header.prepend(icon);
        header.classList.add("with-icon");
      }

      const frame = document.createElement("iframe");
      frame.className = "dict-frame";
      frame.setAttribute("sandbox", "allow-scripts");
      frame.addEventListener("load", () => sendAppearance(frame));
      section.append(header, frame);
      definitions.appendChild(section);
      entryFrames.set(frame.contentWindow, { frame, dictId: result.dict_id });
      const page = { section, header, frame, label, dictionary, dictId: result.dict_id, query, requested: false };
      updateDefinitionLabel(page);
      setExpanded(page, expandAll || (opensFirst === null ? !pageSections.length : dictionary.id === opensFirst));
      pageSections.push(page);
      header.addEventListener("click", () => {
        if (section.classList.contains("collapsed")) {
          openSection(page);
          header.scrollIntoView({ block: "nearest" });
        } else {
          setExpanded(page, false);
        }
      });

      const jump = document.createElement("button");
      jump.type = "button";
      jump.textContent = dictionaryFilename(dictionary.file);
      jump.title = dictionary.file;
      jump.addEventListener("click", () => {
        openSection(page);
        header.focus({ preventScroll: true });
        section.scrollIntoView({ block: "start" });
      });
      jumpList.appendChild(jump);
      if (mobile) {
        mobileJump.add(new Option(jump.textContent, String(jumpList.children.length - 1)));
        mobileJump.hidden = false;
      }
    }
  }

  function setExpanded(page, expanded) {
    const { section, header, frame, dictId, query } = page;
    section.classList.toggle("collapsed", !expanded);
    header.setAttribute("aria-expanded", String(expanded));
    if (!expanded || page.requested) return;
    page.requested = true;
    if (web) {
      web.renderEntry(frame, dictId, query).catch(() => {
        page.requested = false;
        frame.srcdoc = "<p>Could not read this dictionary entry.</p>";
      });
    } else {
      frame.src = `${dictionaryBase(dictId)}?${query}`;
    }
  }

  function openSection(page) {
    if (!expandAll) {
      for (const other of pageSections) {
        if (other !== page) setExpanded(other, false);
      }
    }
    setExpanded(page, true);
  }

  function setAllExpanded(expanded) {
    expandAll = expanded;
    expandButton.setAttribute("aria-pressed", String(expanded));
    for (const page of pageSections) setExpanded(page, expanded);
  }

  function dictionaryBase(dictId) {
    return `${resourceBase}${dictId}/`;
  }

  window.addEventListener("message", event => {
    const entry = entryFrames.get(event.source);
    if (!entry || event.origin !== "null" || !event.data) return;
    const { frame, dictId } = entry;
    const { type, value } = event.data;
    if (type === "height" && Number.isFinite(value)) {
      frame.style.height = `${Math.max(1, Math.min(value, 1_000_000))}px`;
    } else if (type === "anchor" && Number.isFinite(value)) {
      const offset = frame.getBoundingClientRect().top - definitions.getBoundingClientRect().top;
      definitions.scrollBy({ top: offset + value, behavior: "smooth" });
    } else if (type === "selection" && typeof value === "string") {
      if (value.trim()) selectionChanged(frame, value);
    } else if (type === "dismiss-menu") {
      closeSelectionMenu();
    } else if (type === "selection-menu" && typeof value?.text === "string" &&
        Number.isFinite(value.x) && Number.isFinite(value.y) && frame.getClientRects().length) {
      const bounds = frame.getBoundingClientRect();
      const style = getComputedStyle(frame);
      openSelectionMenu(
        value.text,
        bounds.left + parseFloat(style.paddingLeft) + value.x,
        bounds.top + parseFloat(style.paddingTop) + value.y,
        frame
      );
    } else if (typeof value === "string" && value.length <= 8192) {
      if (type === "lookup") lookup(safeDecode(value));
      if (type === "sound") {
        const path = safeDecode(value).replaceAll("\\", "/").replace(/^\/+/, "");
        playSound(resourceUrl(dictId, path), () => web.getResource(dictId, path));
      }
    }
  });

  // Audio is fetched and played from memory: on Linux the media engine
  // cannot stream from the app's custom mdict:// scheme directly.
  const blobUrls = new Map();

  // The promise is cached, so two quick clicks share one download and one blob URL.
  function audioBlobUrl(url, read) {
    if (!blobUrls.has(url)) {
      const loading = (async () => {
        let blob;
        if (web) {
          blob = await read();
          if (!blob) throw new Error("Audio resource not found");
        } else {
          const response = await fetch(url, { cache: "no-store" });
          if (!response.ok) throw new Error(`HTTP ${response.status}`);
          blob = await response.blob();
        }
        return URL.createObjectURL(blob);
      })();
      blobUrls.set(url, loading);
      loading.catch(() => blobUrls.delete(url));
      if (blobUrls.size > 50) {
        const [oldest, blob] = blobUrls.entries().next().value;
        blob.then(URL.revokeObjectURL, () => {});
        blobUrls.delete(oldest);
      }
    }
    return blobUrls.get(url);
  }

  // Only the newest sound plays, even when an earlier one finishes loading later.
  let playRequest = 0;
  async function playSound(url, read) {
    const request = ++playRequest;
    try {
      audio.pause();
      const source = await audioBlobUrl(url, read);
      if (request !== playRequest) return;
      audio.src = source;
      await audio.play();
    } catch (error) {
      if (request === playRequest && error?.name !== "AbortError") {
        setStatus("This sound could not be played (missing file or unsupported format).");
      }
    }
  }

  function resourceUrl(dictId, path) {
    const clean = path.replace(/\\/g, "/").replace(/^\/+/, "");
    return dictionaryBase(dictId) + clean.split("/").map(encodeURIComponent).join("/");
  }

  function safeDecode(text) {
    try {
      return decodeURIComponent(text);
    } catch {
      return text;
    }
  }

  function setupSidebarDivider(divider, sidebar, widthProperty, direction) {
    const minWidth = 120;
    const maxWidth = () => Math.floor(dictionaryBody.clientWidth * 0.33);
    const width = () => Math.round(sidebar.getBoundingClientRect().width);
    const updateRange = () => {
      if (divider.hidden || !width()) return;
      divider.setAttribute("aria-valuemax", maxWidth());
      divider.setAttribute("aria-valuenow", width());
    };
    const resize = nextWidth => {
      const clamped = Math.max(minWidth, Math.min(nextWidth, maxWidth()));
      dictionaryBody.style.setProperty(widthProperty, `${clamped}px`);
      updateRange();
    };
    divider.setAttribute("aria-valuemin", minWidth);
    const observer = new ResizeObserver(updateRange);
    observer.observe(sidebar);
    observer.observe(dictionaryBody);

    let drag;
    divider.addEventListener("pointerdown", event => {
      if (event.button !== 0 || !event.isPrimary) return;
      event.preventDefault();
      divider.focus();
      drag = { x: event.clientX, width: width() };
      divider.setPointerCapture(event.pointerId);
      divider.classList.add("dragging");
      dictionaryBody.classList.add("resizing-sidebars");
    });
    divider.addEventListener("pointermove", event => {
      if (!drag || !divider.hasPointerCapture(event.pointerId)) return;
      resize(drag.width + direction * (event.clientX - drag.x));
    });
    divider.addEventListener("lostpointercapture", () => {
      drag = null;
      divider.classList.remove("dragging");
      dictionaryBody.classList.remove("resizing-sidebars");
    });
    divider.addEventListener("keydown", event => {
      const widths = {
        ArrowLeft: width() - direction * 16,
        ArrowRight: width() + direction * 16,
        Home: minWidth,
        End: maxWidth(),
      };
      if (!Object.hasOwn(widths, event.key)) return;
      event.preventDefault();
      resize(widths[event.key]);
    });
  }

  // ----------------------------------------------------------------- events

  setupSidebarDivider(indexDivider, wordIndex, "--index-width", 1);
  setupSidebarDivider(dictionariesDivider, dictionaryJumps, "--dictionaries-width", -1);

  function openSelectionMenu(text, x, y, source) {
    if (!isSingleWord(text)) return;
    selectedText = text;
    menuSource = source;
    selectionMenu.hidden = false;
    selectionMenu.style.left = `${Math.max(0, Math.min(x, innerWidth - selectionMenu.offsetWidth))}px`;
    selectionMenu.style.top = `${Math.max(0, Math.min(y, innerHeight - selectionMenu.offsetHeight))}px`;
    lookupSelection.focus({ preventScroll: true });
  }

  // The definition menu offers Look up and Copy for one selected word.
  const isSingleWord = text => /^\S+$/.test(text?.trim() ?? "");

  function closeSelectionMenu(restoreFocus = false) {
    if (selectionMenu.hidden) return;
    selectionMenu.hidden = true;
    if (restoreFocus) menuSource?.focus({ preventScroll: true });
    menuSource = null;
    selectedText = "";
  }

  definitions.addEventListener("contextmenu", event => {
    if (event.shiftKey || systemMenu()) return;
    const selection = window.getSelection();
    const text = selection?.toString();
    if (!isSingleWord(text) || !definitions.contains(selection.anchorNode)) return;
    event.preventDefault();
    openSelectionMenu(text, event.clientX, event.clientY, definitions);
  });
  lookupSelection.addEventListener("click", () => {
    const word = selectedText;
    closeSelectionMenu();
    input.focus();
    lookup(word);
  });
  selectAllText.addEventListener("click", () => {
    const source = menuSource;
    closeSelectionMenu();
    if (source?.contentWindow) {
      source.focus({ preventScroll: true });
      source.contentWindow.postMessage({ type: "select-all" }, "*");
    } else if (source) {
      getSelection()?.selectAllChildren(source);
    }
  });
  // The system menu offers "Look up" only when one word is selected, so it is told each new selection.
  let reportedSelection = "";
  function selectionChanged(frame, text) {
    text = text.trim().slice(0, 200);
    lastSelection = { frame, text };
    if (text === reportedSelection) return;
    reportedSelection = text;
    call("selection_changed", { text }).catch(() => {});
  }
  document.addEventListener("selectionchange", () => {
    if (!systemMenu() || document.activeElement?.matches("input, textarea")) return;
    const text = getSelection()?.toString() ?? "";
    if (text.trim()) selectionChanged(null, text);
  });
  // "Look up" in the phone's text selection menu: on iOS, and on Android when the web
  // view has no item of its own.
  window.mdictLookupSelection = () => {
    const own = getSelection()?.toString().trim();
    const last = !lastSelection?.frame || lastSelection.frame.isConnected ? lastSelection?.text.trim() : "";
    const text = own || last;
    lastSelection = null;
    return Boolean(text) && window.mdictExternalLookup(text.slice(0, 200));
  };
  copySelection.addEventListener("click", async () => {
    const text = selectedText;
    closeSelectionMenu(true);
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const active = document.activeElement;
      const buffer = document.createElement("textarea");
      buffer.value = text;
      buffer.style.cssText = "position: fixed; opacity: 0;";
      document.body.appendChild(buffer);
      buffer.select();
      if (!document.execCommand("copy")) setStatus("Could not copy the selected text.");
      buffer.remove();
      active?.focus({ preventScroll: true });
    }
  });
  selectionMenu.addEventListener("keydown", event => {
    if (event.key === "Escape") closeSelectionMenu(true);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const items = [...selectionMenu.querySelectorAll("button")];
      const step = event.key === "ArrowDown" ? 1 : -1;
      items[(items.indexOf(document.activeElement) + step + items.length) % items.length].focus();
    }
  });
  selectionMenu.addEventListener("focusout", event => {
    if (event.relatedTarget && !selectionMenu.contains(event.relatedTarget)) closeSelectionMenu();
  });
  document.addEventListener("pointerdown", event => {
    if (!selectionMenu.contains(event.target)) closeSelectionMenu();
  }, true);
  definitions.addEventListener("scroll", () => closeSelectionMenu());
  window.addEventListener("resize", () => closeSelectionMenu());

  // On phones, typing a new word shows the word index instead of the definitions.
  input.addEventListener("pointerdown", () => showMobileIndex(true));
  input.addEventListener("input", () => {
    browseGroups = false;
    showMobileIndex(true);
    clearTimeout(suggestTimer);
    suggestTimer = setTimeout(updateSuggestions, 80);
  });
  input.addEventListener("focus", () => {
    input.select();
    // Text in the search box is not a definition to look up.
    if (systemMenu()) selectionChanged(null, "");
  });
  input.addEventListener("click", () => {
    if (mobile && input.selectionStart === input.selectionEnd) input.select();
  });
  input.addEventListener("keydown", event => {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter" || event.code === "NumpadEnter") {
      event.preventDefault();
      searchForm.requestSubmit();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      moveSelection(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveSelection(-1);
    } else if (event.key === "Escape") {
      clearSearch();
    }
  });
  document.addEventListener("keydown", event => {
    if (!dictionaryPanel.classList.contains("active")) return;
    if (event.altKey && event.key === "ArrowLeft") goHistory(-1);
    if (event.altKey && event.key === "ArrowRight") goHistory(1);
  });
  searchForm.addEventListener("submit", event => {
    event.preventDefault();
    if (mobile && input.value.trim()) input.blur();
    lookup(input.value);
  });
  document.getElementById("dict-clear").addEventListener("click", () => {
    clearSearch();
    input.focus();
  });
  backButton.addEventListener("click", () => goHistory(-1));
  forwardButton.addEventListener("click", () => goHistory(1));
  // Tapping Word index while it is shown goes back to the first word groups.
  showIndex.addEventListener("click", () => {
    if (dictionaryBody.classList.contains("show-word-index") && groupPath.length && !input.value.trim()) {
      openGroups([]);
    }
    showMobileIndex(true);
  });
  showDefinitions.addEventListener("click", () => showMobileIndex(false));
  mobileJump.addEventListener("change", () => {
    if (mobileJump.value === "") return;
    showMobileIndex(false);
    jumpList.children[Number(mobileJump.value)]?.click();
    mobileJump.value = "";
  });
  chooseButton.addEventListener("click", () => chooseLibrary("choose_folder"));
  chooseFilesButton.addEventListener("click", () => chooseLibrary("choose_files"));
  aboutButton.addEventListener("click", showAbout);
  settingsButton.addEventListener("click", () => {
    settingsTheme.value = appearance.dark ? "dark" : "light";
    settingsTextSize.value = String(appearance.text_size);
    settingsDictionaryName.value = appearance.show_filenames ? "filename" : "title";
    settingsTapLookup.checked = appearance.tap_lookup;
    settingsOrder.disabled = (library?.dictionaries.length ?? 0) < 2;
    orderList.replaceChildren(...(library?.dictionaries ?? []).map(dictionary =>
      Object.assign(new Option(dictionary.title, dictionary.file), { title: dictionary.file })));
    const files = [...orderList.options].map(option => option.value);
    orderSort.value = files.every((file, index) => index === 0 || comparePaths(files[index - 1], file) <= 0)
      ? "path" : "";
    orderList.selectedIndex = 0;
    updateOrderButtons();
    settingsDialog.returnValue = "";
    settingsDialog.showModal();
  });
  orderList.addEventListener("change", updateOrderButtons);
  moveUpButton.addEventListener("click", () => moveDictionary(-1));
  moveDownButton.addEventListener("click", () => moveDictionary(1));
  orderSort.addEventListener("change", () => {
    const sort = orderSort.value;
    if (!sort) return;
    const selected = orderList.value;
    const dictionaries = new Map(library.dictionaries.map(item => [item.file, item]));
    const options = [...orderList.options].sort((a, b) => {
      if (sort === "path") return comparePaths(a.value, b.value);
      if (sort.startsWith("filename")) {
        const direction = sort.endsWith("-desc") ? -1 : 1;
        return direction * compareNames(filename(a.value), filename(b.value));
      }
      if (sort.startsWith("entries")) {
        const count = dictionaries.get(b.value).entries - dictionaries.get(a.value).entries;
        return sort.endsWith("-desc") ? -count : count;
      }
      return sort === "title-desc" ? compareNames(b.text, a.text) : compareNames(a.text, b.text);
    });
    orderList.replaceChildren(...options);
    orderList.value = selected;
    updateOrderButtons();
  });
  settingsDialog.addEventListener("close", async () => {
    if (settingsDialog.returnValue !== "save") return;
    const files = Array.from(orderList.options, option => option.value);
    const folder = files.length > 1 ? currentFolder : null;
    const next = {
      dark: settingsTheme.value === "dark",
      text_size: Number(settingsTextSize.value),
      show_filenames: settingsDictionaryName.value === "filename",
      tap_lookup: settingsTapLookup.checked,
    };
    try {
      await call("save_preferences", { appearance: next, folder, files });
    } catch (error) {
      setStatus(String(error));
      return;
    }
    applyAppearance(next);
    if (!folder || !library || currentFolder !== folder) return;
    if (library.dictionaries.every((dictionary, index) => dictionary.file === files[index])) return;
    applyDictionaryOrder(files);
    if (currentPage) {
      const { title, results, query } = currentPage;
      renderPages(title, results, query);
    } else {
      showWelcome();
    }
  });
  expandButton.addEventListener("click", () => setAllExpanded(true));
  collapseButton.addEventListener("click", () => setAllExpanded(false));

  // ---------------------------------------------------------------- startup

  (async () => {
    mobile = await mobileApp;
    applyAppearance(await call("get_appearance").catch(() => null));
    if (mobile && !web) chooseFilesButton.hidden = true;
    const savedFiles = mobile || web ? [] : await call("saved_files");
    const saved = savedFiles.length ? savedFiles : await call("saved_folder");
    if (saved) {
      await openLibrary(saved);
    } else {
      placeLibraryControls();
      aboutButton.disabled = false;
      showWelcome();
    }
    const shared = mobile && !web ? await call("external_word").catch(() => null) : null;
    if (shared && window.mdictExternalLookup(shared)) return;
    if (!mobile) input.focus();
    else if (!web && saved && library?.dictionaries.length) {
      await call("focus_startup_lookup").catch(() => {
        if (document.activeElement === document.body) input.focus();
      });
    }
  })();
})();
