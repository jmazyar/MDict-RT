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
  const earlierWords = document.getElementById("index-earlier");
  const laterWords = document.getElementById("index-later");
  const definitions = document.getElementById("definitions");
  const folderLabel = document.getElementById("folder-label");
  const statusElement = document.getElementById("dict-status");
  const backButton = document.getElementById("dict-back");
  const forwardButton = document.getElementById("dict-forward");
  const mobileBack = document.getElementById("mobile-back");
  const mobileForward = document.getElementById("mobile-forward");
  const recentButton = document.getElementById("dict-recent");
  const historyDialog = document.getElementById("history-dialog");
  const historyList = document.getElementById("history-list");
  const historyEmpty = document.getElementById("history-empty");
  const historyClear = document.getElementById("history-clear");
  const chooseFilesButton = document.getElementById("choose-files");
  const libraryControls = document.getElementById("library-controls");
  const settingsLibrary = document.getElementById("settings-library");
  const librarySummary = document.getElementById("library-summary");
  const chooseButton = document.getElementById("choose-folder");
  const showIndex = document.getElementById("show-word-index");
  const showDefinitions = document.getElementById("show-mobile-definitions");
  // Phones jump between dictionaries from a sheet that slides up from the bottom.
  const sheetButton = document.getElementById("mobile-dictionary-sheet");
  const sheet = document.getElementById("dictionary-sheet");
  const sheetList = document.getElementById("dictionary-sheet-list");
  const jumpFold = document.getElementById("jump-fold");
  const sheetFold = document.getElementById("sheet-fold");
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
  const hideButton = document.getElementById("dictionary-order-hide");
  const moveUpButton = document.getElementById("dictionary-order-up");
  const moveDownButton = document.getElementById("dictionary-order-down");

  // The word list shows this many words at a time; ▲ and ▼ turn to the next ones.
  const SUGGESTION_LIMIT = 50;
  const INDEX_PAGE = SUGGESTION_LIMIT;
  // A word group with at most this many words lists them instead of smaller groups.
  const GROUP_WORDS = SUGGESTION_LIMIT;
  // More first letters than this, as in Chinese, and the index stays a plain list. Several
  // dictionaries together can start words with a few hundred letters: accented, Greek, IPA, ….
  const MAX_LETTER_GROUPS = 400;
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
  const settingsOpenFirst = document.getElementById("settings-open-first");
  const settingsOpenLast = document.getElementById("settings-open-last");
  const settingsKeepHistory = document.getElementById("settings-keep-history");
  let openFirstChanged = false;
  settingsOpenFirst.addEventListener("change", () => { openFirstChanged = true; });
  // The mobile app uses the system text selection menu; MDict-RT adds "Look up" to it.
  const systemMenu = () => mobile && !web;
  // The newest selected text, here or in an entry. Android's "Look up" uses it, because
  // the selection can already be cleared when the menu item runs.
  let lastSelection = null;
  let selectedText = "";
  let menuSource = null;

  let library = null;
  let currentPage = null;
  // The word a "No entry" page is showing, looked up again when hidden dictionaries change.
  let missingWord = "";
  // Files of the dictionaries hidden in Settings: left out of lookups, the word index, and About.
  let hiddenFiles = new Set();
  const shown = dictionary => !hiddenFiles.has(dictionary.file);
  let expandAll = false;
  // The dictionary whose entry was opened last (its file), when Settings opens the last opened dictionary first.
  let lastOpenedFile = null;
  let showingAbout = false;
  let currentFolder = null;
  let currentSource = null;
  let suggestions = [];
  // The dictionary the word index lists ("Words from"), or null for all of them.
  let indexFilter = null;
  // The chosen word groups, from the top: { prefix, words }, where words means it lists its words.
  let groupPath = [];
  // True while the groups chosen from the path are shown, though the search box has a word.
  let browseGroups = false;
  // The word whose definitions are shown. The path shows its groups, but not while typing.
  let openWord = "";
  let pathRequest = 0;
  // The path of each word shown, by dictionary filter and word.
  const wordPaths = new Map();
  // Word groups already fetched, by dictionary filter and prefix. The top groups need the
  // whole index, so they are kept apart and never dropped.
  const topGroups = new Map();
  const groupCache = new Map();
  let selectedIndex = -1;
  let suggestTimer;
  let suggestRequest = 0;
  let lookupRequest = 0;
  // The words looked up, for Back and Forward. `historyIndex` is the word shown; after the
  // word shown is removed from the history it is halfway between the words around it
  // (such as 1.5), so Back and Forward still go to the words before and after it.
  const history = [];
  let historyIndex = -1;
  const audio = new Audio();
  let appearance = {
    dark: false, color: "teal", text_size: 15, show_filenames: true, tap_lookup: false, group_folders: true, open_first: "", open_last: true,
    keep_history: true, ignore_punctuation: true, ignore_accents: true, similar_spellings: true, base_forms: false, search_anywhere: false,
    chinese_variants: false,
  };
  // The theme colours of Settings › Theme, each light or dark (settings.rs COLORS).
  const THEME_COLORS = ["teal", "blue", "purple", "rose", "orange"];
  // The search options of Settings › Searching, with their defaults. Those that change how
  // the headwords are read for searching make the library open again when they change.
  const SEARCH_DEFAULTS = {
    ignore_punctuation: true, ignore_accents: true, similar_spellings: true, base_forms: false, search_anywhere: false,
    chinese_variants: false,
  };
  const SEARCH_OPTIONS = Object.keys(SEARCH_DEFAULTS);
  const INDEX_OPTIONS = ["ignore_punctuation", "ignore_accents", "chinese_variants"];
  const searchSwitches = Object.fromEntries(SEARCH_OPTIONS.map(option =>
    [option, document.getElementById(`settings-${option.replaceAll("_", "-")}`)]));
  const orderFolders = document.getElementById("dictionary-order-folders");
  const compareNames = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" }).compare;
  const filename = file => file.split(/[\\/]/).pop();
  const dictionaryFilename = file => filename(file).replace(/\.mdx$/i, "");
  const comparePaths = (left, right) => compareNames(left.replaceAll("\\", "/"), right.replaceAll("\\", "/"));

  function sendAppearance(frame) {
    // Only what the frame uses: dictionary scripts in it can read the message.
    const value = { text_size: appearance.text_size, tap_lookup: appearance.tap_lookup, native_menu: systemMenu() };
    frame.contentWindow?.postMessage({ type: "appearance", value }, "*");
  }

  function applyAppearance(value) {
    appearance = {
      dark: value?.dark === true,
      color: THEME_COLORS.includes(value?.color) ? value.color : "teal",
      text_size: [13, 15, 18, 22].includes(value?.text_size) ? value.text_size : 15,
      show_filenames: value?.show_filenames !== false,
      tap_lookup: value?.tap_lookup === true,
      group_folders: value?.group_folders !== false,
      open_first: typeof value?.open_first === "string" ? value.open_first : "",
      open_last: value?.open_last !== false,
      keep_history: value?.keep_history !== false,
      ...Object.fromEntries(SEARCH_OPTIONS.map(option =>
        [option, typeof value?.[option] === "boolean" ? value[option] : SEARCH_DEFAULTS[option]])),
    };
    document.documentElement.dataset.theme = appearance.dark ? "dark" : "light";
    document.documentElement.dataset.color = appearance.color;
    try {
      localStorage.setItem("mdict-theme", appearance.dark ? "dark" : "light");
      localStorage.setItem("mdict-color", appearance.color);
    } catch {}
    document.documentElement.style.setProperty("--reading-text-size", `${appearance.text_size}px`);
    for (const page of pageSections) {
      updateDefinitionLabel(page);
      if (page.frame) sendAppearance(page.frame);
    }
    if (jumps.length) renderJumpTree(jumpList, index => jumps[index].go());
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
  const topbar = dictionaryPanel.querySelector(":scope > .topbar");
  const statusBar = dictionaryPanel.querySelector(":scope > .status-bar");

  // Phones: the search area slides away while a definition is read. Its height is measured
  // each time, since it changes with the text size and the status line.
  function setReadingMode(enabled) {
    if (enabled && mobile) {
      dictionaryPanel.style.setProperty("--topbar-height", `${topbar.offsetHeight}px`);
      dictionaryPanel.style.setProperty("--status-height", `${statusBar.offsetHeight}px`);
    }
    dictionaryPanel.classList.toggle("reading-mode", enabled && mobile);
    lastDefinitionScroll = definitions.scrollTop;
  }

  // When the definitions last moved, for telling a pull at the top from a scroll that reached it.
  let lastScrollMoved = 0;

  // A definition opens with the search area hidden, and scrolling down hides it again.
  // Scrolling up to the top keeps it hidden: one more pull down there shows it (`swiped`),
  // as do Search, the word index, and Back.
  definitions.addEventListener("scroll", () => {
    const position = Math.max(0, definitions.scrollTop);
    const change = position - lastDefinitionScroll;
    lastDefinitionScroll = position;
    if (!change) return;
    lastScrollMoved = performance.now();
    if (!mobile || !currentPage) return;
    const reading = dictionaryPanel.classList.contains("reading-mode");
    if (!reading && change > 0 && position > 24 && !dictionaryPanel.querySelector(".topbar :focus")) {
      setReadingMode(true);
    }
  }, { passive: true });

  // A swipe where the definitions cannot scroll: down at the top shows the search area, and
  // up hides it when the definition is too short to scroll. A swipe down that is still
  // scrolling up to the top does not count; the next one, at the top, does. Swipes over an
  // entry come from its frame as "swipe" messages.
  function swiped(direction) {
    if (!mobile || !currentPage) return;
    const reading = dictionaryPanel.classList.contains("reading-mode");
    if (direction > 0 && reading && definitions.scrollTop <= 0 && performance.now() - lastScrollMoved > 250) {
      setReadingMode(false);
    } else if (direction < 0 && !reading && definitions.scrollHeight <= definitions.clientHeight + 1
        && !dictionaryPanel.querySelector(".topbar :focus")) {
      setReadingMode(true);
    }
  }
  let touchStart = null;
  definitions.addEventListener("touchstart", event => {
    touchStart = event.touches.length === 1 ? { x: event.touches[0].clientX, y: event.touches[0].clientY } : null;
  }, { passive: true });
  definitions.addEventListener("touchmove", event => {
    if (!touchStart || event.touches.length !== 1) return;
    const dx = event.touches[0].clientX - touchStart.x;
    const dy = event.touches[0].clientY - touchStart.y;
    if (Math.abs(dy) < 40 || Math.abs(dy) < Math.abs(dx) * 1.5) return;
    touchStart = null;
    swiped(Math.sign(dy));
  }, { passive: true });

  // Like Back from a definition: the keyboard opens with the word selected, ready to type.
  document.getElementById("show-mobile-search").addEventListener("click", () => {
    setReadingMode(false);
    focusSearch();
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
    // Any open dialog closes first: Copy, History, the Dictionaries sheet, Settings, and on the
    // web the install steps. The last one in the page is the one on top.
    const dialog = [...document.querySelectorAll("dialog[open]")].pop();
    if (!selectionMenu.hidden) closeSelectionMenu();
    else if (dialog) dialog.close();
    else if (showingAbout) {
      const word = wordBeforeAbout();
      if (word) lookup(word, { record: false });
      // A restored history, with no word shown yet: Back opens the newest, as on the desktop.
      else if (library && historyStep(-1) >= 0) goHistory(-1);
      else {
        showingAbout = false;
        updateHistoryButtons();
        showWelcome();
      }
    }
    // From a definition, Back returns to the word search, ready to type; from there it
    // leaves the app.
    else if ((historyIndex > -1 || currentPage) && !dictionaryBody.classList.contains("show-word-index")) {
      showMobileIndex(true);
      focusSearch();
    }
    // In the word groups, Back goes up one level.
    else if (library && showingGroups() && groupPath.length) openGroups(groupPath.slice(0, -1));
    else return false;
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
    // The keyboard, opened at startup, closes for the word's definition.
    if (mobile) input.blur();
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
  // Phones read the chosen folder where it is. A folder that cannot be read that way, such
  // as one in cloud storage, is copied into the app, but only if the user agrees.
  const copyDialog = document.getElementById("copy-dialog");
  function askToCopy({ name, size }) {
    const megabytes = Math.max(1, Math.ceil((size || 0) / 1e6)).toLocaleString();
    document.getElementById("copy-message").textContent =
      `MDict-RT cannot read the dictionaries in “${name}” where they are, for example because the folder ` +
      `is in cloud storage. It can copy them into its own storage instead${size ? `, which needs ${megabytes} MB` : ""}. ` +
      "The copy does not change when the folder does: choose the folder again to copy new dictionaries.";
    copyDialog.returnValue = "";
    copyDialog.showModal();
    return new Promise(resolve => copyDialog.addEventListener("close", () => resolve(copyDialog.returnValue === "copy"), { once: true }));
  }

  async function chooseLibrary(command) {
    if (chooseButton.disabled) return;
    if (settingsDialog.open) settingsDialog.close();
    setChoosing(true);
    // The search box is not focused while the folder picker is open (focus_startup_lookup).
    document.documentElement.dataset.choosing = "true";
    const previousStatus = statusElement.textContent;
    const previousDetails = statusElement.title;
    // Before the first library, the welcome screen gives way to the loading message: a phone
    // lists the chosen folder before the dictionaries open, which can take a moment.
    const first = !library?.dictionaries.length;
    const loading = (title, text) => {
      setStatus(title, text);
      if (first) showMessage(title, text || "Large dictionaries can take a few seconds to index.");
    };
    const restore = () => {
      setStatus(previousStatus, previousDetails);
      if (first) showWelcome();
    };
    try {
      if (mobile || web) loading("Loading dictionaries…");
      let source = await call(command);
      if (source?.copy) {
        restore();
        if (!await askToCopy(source)) return;
        loading("Copying dictionaries…", "Copying a large folder may take a while.");
        source = await call("copy_chosen_folder");
      }
      if (source?.length) await openLibrary(source);
      else restore();
    } catch (error) {
      setStatus(previousStatus, previousDetails);
      showMessage("Could not open the dictionaries", String(error), true);
    } finally {
      delete document.documentElement.dataset.choosing;
      setChoosing(false);
    }
  }

  // Only the newest open counts, when a reload overlaps one the user started.
  let openRequest = 0;
  // From the start until the saved library has opened, or there is none.
  let loadingLibrary = true;
  // `reopen`: the same dictionaries open again with new search settings, so the word shown
  // and the history stay.
  async function openLibrary(source, { reopen = false } = {}) {
    const request = ++openRequest;
    loadingLibrary = true;
    const files = Array.isArray(source) ? source : null;
    const folder = files ? "Selected files" : source;
    ++lookupRequest;
    const previousLibrary = library;
    if (!library?.dictionaries.length && showingAbout) {
      showingAbout = false;
      updateHistoryButtons();
    }
    library = null;
    updateSuggestions();
    setChoosing(true);
    aboutButton.disabled = true;
    setStatus("Loading dictionaries…");
    showMessage("Loading dictionaries…", "Large dictionaries can take a few seconds to index.");
    try {
      const loaded = files ? await call("open_files", { paths: files }) : await call("open_folder", { path: folder });
      if (request !== openRequest) return;
      library = loaded;
      // A phone folder can open from another path, after it was moved or renamed.
      currentFolder = files ? folder : loaded.folder ?? folder;
      currentSource = files ? source : currentFolder;
      folderLabel.textContent = mobile && !web ? loaded.folder_name || "On this device" : files?.length === 1 ? files[0] : currentFolder;
      folderLabel.title = mobile && !web ? "" : files?.join("\n") ?? currentFolder;
      audio.pause();
      for (const url of blobUrls.values()) url.then(URL.revokeObjectURL, () => {});
      blobUrls.clear();
      findListingFolders(library.dictionaries, files ? null : currentFolder);
      applyDictionaryOrder(library.dictionary_order);
      hiddenFiles = new Set(library.hidden_dictionaries ?? []);
      indexFilter = null;
      groupPath = [];
      wordPaths.clear();
      topGroups.clear();
      groupCache.clear();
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
          [mobile && !web ? "The folder contains no readable .mdx dictionaries." : `No .mdx files were found in “${folder}” or its sub-folders.`, ...library.errors],
          true
        );
      } else if (showingAbout) {
        showAbout();
      } else if (reopen && openWord && history.length) {
        // The word shown stays, and so does the history, with any words after it.
        lookup(openWord, { record: false, keepInput: true });
      } else if (input.value.trim()) {
        lookup(input.value.trim());
      } else {
        showWelcome();
      }
      updateSuggestions();
    } catch (error) {
      if (request !== openRequest) return;
      library = previousLibrary;
      updateSuggestions();
      setStatus("");
      showMessage("Could not open the dictionaries", String(error), true);
    } finally {
      if (request === openRequest) {
        loadingLibrary = false;
        setChoosing(false);
        aboutButton.disabled = false;
        placeLibraryControls();
      }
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
    const lines = library.dictionaries.filter(shown).map(d => `• ${d.title} (${d.entries.toLocaleString()} entries)`);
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
    updateHistoryButtons();
    const pages = (library?.dictionaries ?? []).filter(shown).map(({ id, title }) => ({ dict_id: id, title }));
    renderPages("About dictionaries", pages, "about");
  }

  // "Words from": the word index of every dictionary, or of only one.
  function fillIndexDictionaries() {
    const dictionaries = (library?.dictionaries ?? []).filter(shown);
    if (!dictionaries.some(dictionary => dictionary.id === indexFilter)) indexFilter = null;
    indexDictionary.replaceChildren(new Option("All dictionaries", ""), ...dictionaries.map(dictionary =>
      new Option(appearance.show_filenames ? dictionaryFilename(dictionary.file) : dictionary.title, String(dictionary.id))));
    indexDictionary.value = indexFilter === null ? "" : String(indexFilter);
    indexDictionary.hidden = dictionaries.length < 2;
    indexTools.hidden = indexDictionary.hidden && indexPath.hidden;
  }
  indexDictionary.addEventListener("change", () => {
    cancelMoves();
    indexFilter = indexDictionary.value === "" ? null : Number(indexDictionary.value);
    groupPath = [];
    updateSuggestions();
  });

  // The folder each dictionary is listed under, relative to the opened folder. A folder named
  // after the one dictionary it holds (Sample 2024/Sample 2024.mdx) is that dictionary's own
  // folder, so the dictionary is listed with the folder above it.
  let listingFolders = new Map();
  const normalPath = path => path.replaceAll("\\", "/").replace(/\/+$/, "");
  const parentPath = path => path.includes("/") ? path.replace(/\/+[^/]*$/, "") : "";

  function findListingFolders(dictionaries, root) {
    const top = root ? normalPath(root) : null;
    const inside = dir => !top || dir.startsWith(`${top}/`);
    // A folder's dictionaries come with paths inside it; individual files with full paths.
    const full = file => top ? `${top}/${normalPath(file)}` : normalPath(file);
    // Dictionaries in each folder, sub-folders included.
    const counts = new Map();
    for (const { file } of dictionaries) {
      for (let dir = parentPath(full(file)); dir && dir !== top && inside(dir);) {
        counts.set(dir, (counts.get(dir) ?? 0) + 1);
        const up = parentPath(dir);
        if (up === dir) break;
        dir = up;
      }
    }
    listingFolders = new Map(dictionaries.map(({ file }) => {
      let dir = parentPath(full(file));
      if (dir !== top && counts.get(dir) === 1 && filename(dir).toLowerCase() === dictionaryFilename(file).toLowerCase()) {
        dir = parentPath(dir);
      }
      const label = top && dir === top ? filename(top) : top && inside(dir) ? dir.slice(top.length + 1) : filename(dir);
      return [file, { dir, label }];
    }));
  }

  // Folder by folder, then by filename: the default order.
  const compareByFolder = (a, b) =>
    comparePaths(listingFolders.get(a)?.dir ?? "", listingFolders.get(b)?.dir ?? "")
    || compareNames(filename(a), filename(b));

  function applyDictionaryOrder(files) {
    const ranks = new Map(files.map((file, index) => [file, index]));
    const rank = dictionary => ranks.get(dictionary.file) ?? files.length;
    library.dictionaries.sort((a, b) => rank(a) - rank(b) || compareByFolder(a.file, b.file));
  }

  // The order in Settings: each dictionary, in order, and whether it is hidden. With
  // "Show folders", the list shows the folders instead, and moves or hides a folder's
  // dictionaries together.
  let orderItems = [];
  // Folder rows have values no file can have.
  const FOLDER_ROW = "\u0000";
  const orderFolder = file => listingFolders.get(file)?.dir ?? "";
  const byFolders = () => orderFolders.checked && new Set(orderItems.map(item => orderFolder(item.file))).size > 1;

  // Each folder's dictionaries together, the folders in the order of their first dictionary.
  function gatherFolders() {
    const groups = new Map();
    for (const item of orderItems) {
      const dir = orderFolder(item.file);
      if (!groups.has(dir)) groups.set(dir, []);
      groups.get(dir).push(item);
    }
    orderItems = [...groups.values()].flat();
    return [...groups];
  }

  function renderOrderList(selected = orderList.value) {
    const folders = byFolders();
    orderList.setAttribute("aria-label", folders ? "Folder order" : "Dictionary order");
    if (folders) {
      orderList.replaceChildren(...gatherFolders().map(([dir, items]) => {
        const label = listingFolders.get(items[0].file)?.label || "Other";
        const hidden = items.filter(item => item.hidden).length;
        const count = `${items.length} ${items.length === 1 ? "dictionary" : "dictionaries"}`;
        const note = hidden === items.length ? ", hidden" : hidden ? `, ${hidden} hidden` : "";
        const option = new Option(`${label} (${count}${note})`, FOLDER_ROW + dir);
        option.title = items.map(item => item.name).join("\n");
        option.classList.toggle("hidden-dictionary", hidden === items.length);
        return option;
      }));
    } else {
      orderList.replaceChildren(...orderItems.map(item => {
        // Listed by filename; the title and the full path show on hover.
        const option = new Option(item.name + (item.hidden ? " (hidden)" : ""), item.file);
        option.title = `${item.title}\n${item.file}`;
        option.classList.toggle("hidden-dictionary", item.hidden);
        return option;
      }));
    }
    orderList.value = selected;
    if (orderList.selectedIndex < 0) orderList.selectedIndex = 0;
    updateOrderButtons();
  }

  // The dictionaries of the selected row: one, or a folder's.
  function selectedOrderItems() {
    const value = orderList.value;
    if (!value) return [];
    if (!value.startsWith(FOLDER_ROW)) return orderItems.filter(item => item.file === value);
    return orderItems.filter(item => orderFolder(item.file) === value.slice(FOLDER_ROW.length));
  }

  function updateOrderButtons() {
    const index = orderList.selectedIndex;
    moveUpButton.disabled = index <= 0;
    moveDownButton.disabled = index < 0 || index >= orderList.length - 1;
    const items = selectedOrderItems();
    hideButton.disabled = !items.length;
    hideButton.textContent = items.length && items.every(item => item.hidden) ? "Show" : "Hide";
  }

  function moveOrderRow(delta) {
    const index = orderList.selectedIndex;
    if (index < 0 || !orderList.options[index + delta]) return;
    const rows = byFolders() ? gatherFolders().map(([, items]) => items) : orderItems.map(item => [item]);
    [rows[index], rows[index + delta]] = [rows[index + delta], rows[index]];
    orderItems = rows.flat();
    orderSort.value = "";
    renderOrderList();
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
    const words = await call("suggest_words",
      { prefix, limit: SUGGESTION_LIMIT, dictionary: indexFilter, anywhere: appearance.search_anywhere })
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
  // The group of words that start with a digit or symbol, shown as "#". A real headword
  // can start with "#", so the group has a name no headword has.
  const SYMBOLS = "\u0000symbols";
  // The groups under `prefix`, or null when they could not be read. Each request is kept
  // until other dictionaries are opened, so moving between words does not scan the index
  // again; a failed one is tried again next time.
  function fetchGroups(prefix, filter = indexFilter) {
    const cache = prefix ? groupCache : topGroups;
    const key = `${filter}\n${prefix}`;
    let groups = cache.get(key);
    if (!groups) {
      groups = call("index_groups", { prefix, dictionary: filter }).catch(() => {
        if (cache.get(key) === groups) cache.delete(key);
        return null;
      });
      cache.set(key, groups);
      if (groupCache.size > 64) groupCache.delete(groupCache.keys().next().value);
    }
    return groups;
  }

  function enterGroup([prefix, count]) {
    groupPath.push({ prefix, words: prefix !== SYMBOLS && count <= GROUP_WORDS });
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
      let groups = await fetchGroups(prefix === SYMBOLS ? "" : prefix) ?? [];
      if (request !== suggestRequest) return true;
      if (!prefix && !groups.length) return false;
      if (!prefix) {
        const letters = groups.filter(([group]) => isLetter(group));
        if (letters.length > MAX_LETTER_GROUPS) return false;
        const symbols = groups.reduce((sum, [group, count]) => isLetter(group) ? sum : sum + count, 0);
        groups = symbols ? [[SYMBOLS, symbols], ...letters] : letters;
      } else if (prefix === SYMBOLS) {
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
    if (prefix === SYMBOLS) return "#";
    const [first = "", ...rest] = prefix;
    return first.toLocaleUpperCase() + rest.join("").replaceAll(" ", "␣");
  }

  function renderGroups(groups, current) {
    // The path these groups are under: a second tap before the next groups show does not
    // add another step.
    const base = groupPath.slice();
    suggestions = [];
    selectedIndex = -1;
    wordList.replaceChildren();
    wordList.hidden = true;
    indexGroups.hidden = false;
    updateIndexButtons();
    indexGroups.replaceChildren(...groups.map(([prefix, count]) => {
      const button = document.createElement("button");
      button.type = "button";
      if (prefix === current) {
        // The word that is the group's name itself, such as "ab" among Aba, Abb, ….
        // The index key is lowercase; the headword itself may be "AIDS" or "Paris".
        button.className = "index-group index-word";
        button.textContent = prefix;
        const spelling = call("suggest_words", { prefix, limit: 1, dictionary: indexFilter })
          .then(([word]) => word || prefix, () => prefix);
        spelling.then(word => { button.textContent = word; });
        button.addEventListener("click", async () => {
          const word = await spelling;
          if (mobile) input.blur();
          showInSearch(word);
          lookup(word, { keepInput: true });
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
        groupPath = base.slice();
        enterGroup([prefix, count]);
        updateSuggestions();
      });
      return button;
    }));
    indexGroups.scrollTop = 0;
    renderIndexPath();
  }

  // A path above the index shows the chosen groups, All › A › Ab, to go back up. With a word
  // open, it shows the groups the word is in instead.
  // `shown`, a word of the list, gives the groups of that word instead: after turning a
  // page of a group's words, the list has left the chosen group.
  async function renderIndexPath(shown) {
    const request = ++pathRequest;
    const groups = showingGroups() && !shown;
    const word = input.value.trim();
    const steps = shown ? await wordPath(shown)
      : groups ? (groupPath.length ? groupPath : null)
      : word.toLowerCase() === openWord.toLowerCase() ? await wordPath(word) : null;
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
  // null when the index has no groups. Requests for the same word share one answer.
  function wordPath(word) {
    const key = word.toLowerCase();
    const filter = indexFilter;
    const cached = `${filter}\n${key}`;
    if (!wordPaths.has(cached)) {
      if (wordPaths.size > 200) wordPaths.clear();
      const path = findWordPath(word, filter).then(steps => {
        if (steps === undefined && wordPaths.get(cached) === path) wordPaths.delete(cached);
        return steps ?? null;
      });
      wordPaths.set(cached, path);
    }
    return wordPaths.get(cached);
  }

  // undefined when groups could not be read, so the answer is not kept.
  async function findWordPath(word, filter) {
    // The groups are made from the headwords as written: “Kamehameha the Great.” is under #, “.
    const key = word.trim().toLowerCase();
    let groups = await fetchGroups("", filter);
    if (!groups) return undefined;
    if (!groups.length || groups.filter(([group]) => isLetter(group)).length > MAX_LETTER_GROUPS) return null;
    const steps = isLetter(key) ? [] : [{ prefix: SYMBOLS, words: false }];
    for (;;) {
      const prefix = steps.at(-1)?.prefix ?? "";
      const level = prefix === SYMBOLS ? groups.filter(([group]) => !isLetter(group)) : groups;
      const child = level.find(([group]) => group !== prefix && key.startsWith(group));
      if (!child) return steps;
      // As in the groups, a group with only one group under it is replaced by that one.
      if (steps.length && level.length === 1) steps.pop();
      steps.push({ prefix: child[0], words: child[1] <= GROUP_WORDS });
      if (steps.at(-1).words) return steps;
      groups = await fetchGroups(child[0], filter);
      if (!groups) return undefined;
    }
  }

  function clearSearch() {
    clearTimeout(suggestTimer);
    suggestTimer = null;
    cancelMoves();
    browseGroups = false;
    input.value = "";
    updateSuggestions();
  }

  function wordButton(word) {
    const item = document.createElement("button");
    item.type = "button";
    item.className = "word";
    // The inner span shortens long words with "…".
    const text = document.createElement("span");
    text.textContent = word;
    item.append(text);
    return item;
  }

  function renderSuggestions(words, prefix = "") {
    suggestions = words;
    selectedIndex = -1;
    // Without a search, the index starts at its first word.
    indexStart = !prefix;
    indexEnd = !prefix && words.length < SUGGESTION_LIMIT;
    wordList.hidden = false;
    indexGroups.hidden = true;
    renderIndexPath();
    wordList.replaceChildren(...words.map(wordButton));
    wordList.scrollTop = 0;
    updateIndexButtons();
  }

  // The word list shows one page of the whole index at a time: ▲ and ▼ turn to the words
  // before and after, like the pages of a printed dictionary.
  let indexStart = true;
  let indexEnd = true;
  // The search whose page is being turned, if any.
  let indexLoading = 0;

  function updateIndexButtons() {
    const list = !wordList.hidden && suggestions.length > 0;
    earlierWords.hidden = !list || indexStart;
    laterWords.hidden = !list || indexEnd;
    earlierWords.disabled = laterWords.disabled = indexLoading !== 0;
  }
  earlierWords.addEventListener("click", () => turnPage(false));
  laterWords.addEventListener("click", () => turnPage(true));

  // Shows the words after the list, or before it. False when there are none.
  async function turnPage(forward) {
    const request = suggestRequest;
    if (indexLoading === request || !suggestions.length) return false;
    indexLoading = request;
    updateIndexButtons();
    const from = forward ? suggestions[suggestions.length - 1] : suggestions[0];
    const words = await call("browse_words", { from, forward, limit: INDEX_PAGE, dictionary: indexFilter })
      .catch(() => null);
    if (indexLoading === request) indexLoading = 0;
    if (request !== suggestRequest || !words) {
      updateIndexButtons();
      return false;
    }
    if (forward) indexEnd = words.length < INDEX_PAGE;
    else indexStart = words.length < INDEX_PAGE;
    if (words.length) {
      if (forward) indexStart = false;
      else indexEnd = false;
      suggestions = words;
      selectedIndex = -1;
      wordList.replaceChildren(...words.map(wordButton));
      // Going back, the words nearest the last page are at the bottom.
      wordList.scrollTop = forward ? 0 : wordList.scrollHeight;
      // A group's chosen step no longer matches the words shown.
      if (showingGroups()) renderIndexPath(words[0]);
    }
    updateIndexButtons();
    return words.length > 0;
  }

  wordList.addEventListener("click", event => {
    const item = event.target.closest(".word");
    const index = item ? Array.prototype.indexOf.call(wordList.children, item) : -1;
    if (index < 0) return;
    select(index);
    if (mobile) input.blur();
    showInSearch(suggestions[index]);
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
  // Counts arrow moves and edits of the search box, so that a move waiting for a page of
  // words gives way to typing.
  let moveRequest = 0;
  function cancelMoves() {
    clearTimeout(moveTimer);
    ++moveRequest;
  }
  async function moveSelection(delta) {
    // Keys pressed right after typing move through the words of what was typed.
    if (suggestTimer) {
      clearTimeout(suggestTimer);
      suggestTimer = null;
      await updateSuggestions();
    }
    if (!suggestions.length) return;
    const request = ++moveRequest;
    const list = suggestRequest;
    let next;
    // Moving past either end turns the page, as ▲ and ▼ do.
    if (selectedIndex === 0 && delta < 0 && !indexStart && await turnPage(false)) next = suggestions.length - 1;
    else if (selectedIndex === suggestions.length - 1 && delta > 0 && !indexEnd && await turnPage(true)) next = 0;
    else {
      const last = suggestions.length - 1;
      next = selectedIndex < 0 ? 0 : Math.max(0, Math.min(last, selectedIndex + delta));
    }
    if (request !== moveRequest || list !== suggestRequest) return;
    select(next);
    const word = suggestions[next];
    showInSearch(word);
    clearTimeout(moveTimer);
    moveTimer = setTimeout(() => lookup(word, { keepInput: true }), 120);
  }

  // A word chosen from the word index goes into the search box, selected, so that typing
  // replaces it. On the desktop the search box takes the keys again; a phone keeps its
  // keyboard closed while reading.
  function showInSearch(word) {
    input.value = word;
    if (!mobile && document.activeElement !== input) input.focus({ preventScroll: true });
    if (document.activeElement === input) input.select();
  }

  // ----------------------------------------------------------------- lookup

  async function lookup(word, { record = true, keepInput = false } = {}) {
    clearTimeout(moveTimer);
    word = word.trim();
    if (!word) return;
    if (!library) {
      // Words typed while the dictionaries load are looked up when they are ready.
      if (!loadingLibrary) {
        showMessage("No dictionaries loaded", "Choose your .mdx files, or the folder that contains them, first.", true);
      }
      return;
    }
    showingAbout = false;
    showMobileIndex(false);
    // A definition opens with the search area out of the way, unless a word is being typed:
    // typed and searched, tapped in an entry, or chosen from the word index or history.
    if (mobile && document.activeElement !== input) setReadingMode(true);
    if (!keepInput && input.value.trim() !== word) {
      browseGroups = false;
      input.value = word;
      updateSuggestions();
    }
    openWord = word;
    renderIndexPath();
    if (record) {
      history.splice(Math.floor(historyIndex) + 1);
      if (history[history.length - 1] !== word) history.push(word);
      history.splice(0, history.length - HISTORY_LIMIT);
      historyIndex = history.length - 1;
      // Without Keep the history, a lookup changes nothing saved (the pins are saved as they change).
      if (appearance.keep_history) saveHistory();
    }
    updateHistoryButtons();

    const request = ++lookupRequest;
    try {
      // The entries of the word's English base forms follow its own, in each dictionary.
      const also = appearance.base_forms ? baseForms(word) : [];
      let results = await call("lookup_word", { word, also });
      if (request !== lookupRequest) return;

      // Resolve the fallback against the requested word, even if the index
      // still shows results for an empty or earlier search.
      if (!results.length) {
        const [fallback] = await call("suggest_words", { prefix: word, limit: 1 });
        if (request !== lookupRequest) return;
        if (fallback && fallback !== word) {
          results = await call("lookup_word", { word: fallback, also: appearance.base_forms ? baseForms(fallback) : [] });
          if (request !== lookupRequest) return;
          if (results.length) {
            if (suggestions[0] === fallback) select(0);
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

  // The history position Back (-1) or Forward (1) goes to.
  const historyStep = delta => delta < 0 ? Math.ceil(historyIndex) - 1 : Math.floor(historyIndex) + 1;

  // The word shown before About, if any (also after it was removed from History).
  function wordBeforeAbout() {
    if (historyIndex < 0) return "";
    return (Number.isInteger(historyIndex) ? history[historyIndex] : openWord) || "";
  }

  function updateHistoryButtons() {
    backButton.disabled = mobileBack.disabled = historyStep(-1) < 0 && !(showingAbout && wordBeforeAbout());
    forwardButton.disabled = mobileForward.disabled = historyStep(1) >= history.length;
  }

  function goHistory(delta) {
    // During loading a lookup would wait, while the position had already moved.
    if (!library) return;
    // From About, Back returns to the word shown before it, as on phones.
    const word = delta < 0 && showingAbout ? wordBeforeAbout() : "";
    if (word) {
      lookup(word, { record: false });
      return;
    }
    const index = historyStep(delta);
    if (index < 0 || index >= history.length) return;
    historyIndex = index;
    lookup(history[index], { record: false });
  }

  // Words pinned in History, newest first: they stay in the list until removed by hand.
  const pinned = [];

  // Takes every visit of the words `remove` picks out of the history. Visits of one word
  // that end up next to each other become one, so Back does not show the same word twice.
  function removeFromHistory(remove) {
    const kept = [];
    const position = new Map();
    let before = -1;
    history.forEach((visit, index) => {
      if (remove(visit)) return;
      if (kept[kept.length - 1] !== visit) kept.push(visit);
      position.set(index, kept.length - 1);
      if (index < historyIndex) before = kept.length - 1;
    });
    historyIndex = position.get(historyIndex) ?? before + 0.5;
    history.splice(0, history.length, ...kept);
    updateHistoryButtons();
    saveHistory();
  }

  // Saved for the next start, when Settings keep it; a moment after the last change, so
  // quick steps through words write once.
  const HISTORY_LIMIT = 500;
  let historyTimer = null;
  function flushHistory() {
    clearTimeout(historyTimer);
    historyTimer = null;
    // Pinned words are saved even when the history is not kept.
    call("save_history", { words: appearance.keep_history ? [...history] : [], pinned: [...pinned] })
      .catch(error => setStatus(String(error)));
  }
  function saveHistory() {
    clearTimeout(historyTimer);
    historyTimer = setTimeout(flushHistory, 500);
  }
  // A change waiting to be saved is saved at once when the app is closed or goes to the
  // background, where a phone may end it.
  const flushPendingHistory = () => { if (historyTimer !== null) flushHistory(); };
  document.addEventListener("visibilitychange", () => { if (document.hidden) flushPendingHistory(); });
  window.addEventListener("pagehide", flushPendingHistory);

  // The saved history comes back with no word shown: Back opens the newest word.
  function restoreHistory(saved) {
    const words = list => Array.isArray(list) ? list.filter(word => typeof word === "string" && word.trim()) : [];
    if (history.length || pinned.length) return;
    history.push(...words(saved?.words).slice(-HISTORY_LIMIT));
    pinned.push(...new Set(words(saved?.pinned).slice(0, HISTORY_LIMIT)));
    historyIndex = history.length ? history.length - 0.5 : -1;
    updateHistoryButtons();
  }

  const closeIcon = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m7.5 7.5 9 9m0-9-9 9" /></svg>';
  const pinIcon = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 4h6l-1 6 3 3H7l3-3z" /><path d="M12 13v7" /></svg>';

  // Moves the keys to the same button of the row now at `index`, or to Close.
  function focusHistoryRow(index, button) {
    const rows = historyList.children;
    (rows[Math.min(index, rows.length - 1)]?.querySelector(button)
      ?? historyDialog.querySelector(".settings-footer .primary")).focus();
  }

  // The words looked up, newest first, as Back and Forward go through them; pinned words stay
  // in their place. Pinned words no longer in the history (after a restart without it, or
  // after many words) come last.
  function renderHistory() {
    const recent = [...new Set([...history].reverse())];
    const words = [...recent, ...pinned.filter(word => !recent.includes(word))];
    historyList.replaceChildren(...words.map(word => {
      const item = document.createElement("li");
      const open = document.createElement("button");
      open.type = "button";
      open.className = "history-word";
      open.textContent = word;
      if (word === openWord) open.setAttribute("aria-current", "true");
      open.addEventListener("click", () => {
        historyDialog.close();
        lookup(word);
      });
      const remove = document.createElement("button");
      remove.type = "button";
      remove.className = "history-remove";
      remove.title = "Remove";
      remove.setAttribute("aria-label", `Remove “${word}” from the history`);
      remove.innerHTML = closeIcon;
      remove.addEventListener("click", () => {
        const index = [...historyList.children].indexOf(item);
        if (pinned.includes(word)) pinned.splice(pinned.indexOf(word), 1);
        removeFromHistory(visit => visit === word);
        renderHistory();
        // Keeps the keys on the list, on the word that took this one's place.
        focusHistoryRow(index, ".history-remove");
      });
      const pin = document.createElement("button");
      pin.type = "button";
      pin.className = "history-pin";
      pin.title = pinned.includes(word) ? "Unpin" : "Pin";
      pin.setAttribute("aria-label", `Pin “${word}”`);
      pin.setAttribute("aria-pressed", String(pinned.includes(word)));
      pin.innerHTML = pinIcon;
      pin.addEventListener("click", () => {
        if (pinned.includes(word)) pinned.splice(pinned.indexOf(word), 1);
        else pinned.unshift(word);
        saveHistory();
        renderHistory();
        // A word unpinned that is no longer in the history leaves the list.
        focusHistoryRow([...historyList.querySelectorAll(".history-word")].findIndex(row => row.textContent === word), ".history-pin");
      });
      item.append(open, pin, remove);
      return item;
    }));
    historyEmpty.hidden = words.length > 0;
    // Clear all leaves the pinned words.
    historyClear.disabled = words.every(word => pinned.includes(word));
  }

  // -------------------------------------------------------------- rendering

  // The dictionaries with the current word, for the jump list and the phone sheet.
  const jumps = [];
  // Folders folded in the jump list stay folded for the next word.
  const foldedFolders = new Set();

  // The jump list as a tree: a folder for each folder of dictionaries with the word, holding
  // their filenames, as Settings lists them. Show folders off gives a plain list.
  function renderJumpTree(container, pick) {
    const groups = new Map();
    jumps.forEach((jump, index) => {
      const folder = appearance.group_folders ? listingFolders.get(jump.file)?.label ?? "" : "";
      if (!groups.has(folder)) groups.set(folder, []);
      groups.get(folder).push(index);
    });
    const item = index => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = jumps[index].name;
      button.title = jumps[index].file;
      button.addEventListener("click", () => pick(index));
      return button;
    };
    if (groups.has("")) {
      container.replaceChildren(...jumps.map((_, index) => item(index)));
      updateFoldButtons();
      return;
    }
    container.replaceChildren(...[...groups].map(([folder, indexes]) => {
      const node = document.createElement("details");
      node.className = "jump-folder";
      node.open = !foldedFolders.has(folder);
      const summary = document.createElement("summary");
      const count = document.createElement("span");
      count.className = "jump-count";
      // The number is read out with its noun; aria-label is not read on a plain span.
      const noun = document.createElement("span");
      noun.className = "visually-hidden";
      noun.textContent = indexes.length === 1 ? " dictionary" : " dictionaries";
      count.append(String(indexes.length), noun);
      summary.append(folder, count);
      node.append(summary, ...indexes.map(item));
      node.addEventListener("toggle", () => {
        if (node.open) foldedFolders.delete(folder);
        else foldedFolders.add(folder);
        updateFoldButtons();
      });
      return node;
    }));
    updateFoldButtons();
  }

  // The button beside each list's heading: − folds every folder, + unfolds them all.
  function updateFoldButtons() {
    for (const [button, list] of [[jumpFold, jumpList], [sheetFold, sheetList]]) {
      const folders = [...list.querySelectorAll(".jump-folder")];
      button.hidden = !folders.length;
      const anyOpen = folders.some(folder => folder.open);
      button.textContent = anyOpen ? "−" : "+";
      const label = anyOpen ? "Fold all folders" : "Unfold all folders";
      button.title = label;
      button.setAttribute("aria-label", label);
    }
  }
  for (const [button, list] of [[jumpFold, jumpList], [sheetFold, sheetList]]) {
    button.addEventListener("click", () => {
      const folders = [...list.querySelectorAll(".jump-folder")];
      const open = !folders.some(folder => folder.open);
      // Each folder's toggle event remembers the choice.
      for (const folder of folders) folder.open = open;
    });
  }

  function showDictionaryJumps(visible) {
    dictionaryJumps.hidden = dictionariesDivider.hidden = !visible;
    dictionaryBody.classList.toggle("has-dictionary-jumps", visible);
  }

  function resetDefinitions() {
    closeSelectionMenu();
    definitions.replaceChildren();
    definitions.scrollTop = 0;
    // The new page starting at the top is not the reader scrolling up: the search area
    // stays hidden.
    lastDefinitionScroll = 0;
    entryFrames.clear();
    pageSections.length = 0;
    currentPage = null;
    missingWord = "";
    expandButton.disabled = collapseButton.disabled = true;
    jumpList.replaceChildren();
    updateFoldButtons();
    jumps.length = 0;
    sheetButton.hidden = true;
    if (sheet.open) sheet.close();
    showDictionaryJumps(false);
  }

  // English base forms, looked up with the word when Settings › Searching has them on:
  // irregular forms first, then the endings -s, -es, -ies, -ves, -ed, -ing, -er, -est and
  // -ly. Candidates that are not headwords simply find nothing.
  const IRREGULAR = new Map(`
    am:be is:be are:be was:be were:be been:be being:be has:have had:have does:do did:do done:do
    went:go gone:go goes:go arose:arise arisen:arise awoke:awake awoken:awake bore:bear borne:bear
    beaten:beat became:become began:begin begun:begin bent:bend bit:bite bitten:bite bled:bleed
    blew:blow blown:blow broke:break broken:break bred:breed brought:bring built:build burnt:burn
    bought:buy caught:catch chose:choose chosen:choose came:come crept:creep dealt:deal dug:dig
    drew:draw drawn:draw dreamt:dream drank:drink drunk:drink drove:drive driven:drive ate:eat
    eaten:eat fell:fall fallen:fall fed:feed felt:feel fought:fight found:find fled:flee flew:fly
    flown:fly forbade:forbid forbidden:forbid forgot:forget forgotten:forget forgave:forgive
    forgiven:forgive froze:freeze frozen:freeze got:get gotten:get gave:give given:give
    ground:grind grew:grow grown:grow hung:hang heard:hear hid:hide hidden:hide held:hold kept:keep
    knelt:kneel knew:know known:know laid:lay led:lead leapt:leap learnt:learn left:leave lent:lend
    lain:lie lit:light lost:lose made:make meant:mean met:meet paid:pay ran:run rang:ring rung:ring
    rose:rise risen:rise rode:ride ridden:ride said:say saw:see seen:see sought:seek sold:sell
    sent:send shook:shake shaken:shake shone:shine shot:shoot shown:show shrank:shrink
    shrunk:shrink sang:sing sung:sing sank:sink sunk:sink sat:sit slept:sleep slid:slide
    spoke:speak spoken:speak sped:speed spent:spend spun:spin spat:spit sprang:spring
    sprung:spring stood:stand stole:steal stolen:steal stuck:stick stung:sting stank:stink
    stunk:stink strode:stride struck:strike strove:strive striven:strive swore:swear sworn:swear
    swept:sweep swam:swim swum:swim swung:swing took:take taken:take taught:teach tore:tear
    torn:tear told:tell thought:think threw:throw thrown:throw understood:understand woke:wake
    woken:wake wore:wear worn:wear wove:weave woven:weave wept:weep won:win wound:wind wrote:write
    written:write withdrew:withdraw withdrawn:withdraw mistook:mistake mistaken:mistake
    overcame:overcome undertook:undertake undertaken:undertake
    men:man women:woman children:child feet:foot teeth:tooth geese:goose mice:mouse lice:louse
    oxen:ox people:person criteria:criterion phenomena:phenomenon analyses:analysis crises:crisis
    theses:thesis cacti:cactus fungi:fungus nuclei:nucleus radii:radius stimuli:stimulus
    indices:index matrices:matrix appendices:appendix vertices:vertex dice:die
    better:good best:good worse:bad worst:bad more:many most:many less:little least:little
    further:far furthest:far farther:far farthest:far elder:old eldest:old
  `.trim().split(/\s+/).map(pair => pair.split(":")));
  const ENDINGS = [
    ["ies", ["y"]], ["ves", ["f", "fe"]], ["es", [""]], ["s", [""]],
    ["ied", ["y"]], ["ed", ["", "e", "double"]],
    ["ying", ["ie"]], ["ing", ["", "e", "double"]],
    ["iest", ["y"]], ["ier", ["y"]], ["est", ["", "e", "double"]], ["er", ["", "e", "double"]],
    ["ily", ["y"]], ["ly", [""]],
  ];
  function baseForms(word) {
    const typed = word.trim().toLowerCase();
    // A possessive, such as "dog's", is tried without its 's first.
    const lower = typed.replace(/['’]s$/, "");
    if (!/^[a-z]+$/.test(lower)) return [];
    const forms = new Set([lower]);
    if (IRREGULAR.has(lower)) forms.add(IRREGULAR.get(lower));
    // Endings only from three letters on: "is" or "as" are not plurals.
    for (const [ending, replacements] of lower.length < 3 ? [] : ENDINGS) {
      if (!lower.endsWith(ending)) continue;
      const stem = lower.slice(0, -ending.length);
      // lying → lie keeps a stem of one letter.
      if (stem.length < (ending === "ying" ? 1 : 2) || (ending === "s" && /(?:ss|us|is)$/.test(lower))) continue;
      for (const replacement of replacements) {
        // running → run, bigger → big.
        if (replacement === "double") {
          if (/([bdgklmnprtz])\1$/.test(stem)) forms.add(stem.slice(0, -1));
        } else {
          forms.add(stem + replacement);
        }
      }
    }
    forms.delete(typed);
    return [...forms];
  }

  function renderDefinitions(word, results) {
    if (!results.length) {
      const box = showMessage(`No entry for “${word}”`, "Check the spelling or pick a word from the list.");
      missingWord = word;
      if (!appearance.similar_spellings) return;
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
    if (frame) frame.title = name;
  }

  function renderPages(title, results, query) {
    resetDefinitions();
    currentPage = { title, results, query };
    showMobileIndex(false);
    if (query === "about") {
      const credit = document.createElement("p");
      credit.className = "app-credit";
      credit.textContent = `MDict-RT is an .mdx/.mdd dictionary tool built with Rust and ${web ? "WebAssembly" : "Tauri"} by Javad Mazyar.`;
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
    // The dictionary opened: the one the word index shows, then (as Settings says) the one
    // opened last, then the chosen one, each only when it has the word; else the first.
    const withWord = file => file
      ? library.dictionaries.find(dictionary => dictionary.file === file && resultsByDictionary.has(dictionary.id))?.id
      : undefined;
    const opensFirst = query === "about" ? null
      : resultsByDictionary.has(indexFilter) ? indexFilter
      : (appearance.open_last ? withWord(lastOpenedFile) : undefined) ?? withWord(appearance.open_first) ?? null;
    // The section opened first, when it is not the first one, is scrolled into view.
    let firstOpened = null;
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
      // The desktop app finds the icon only when an About page asks for it.
      if (query === "about" && (dictionary.icon || !web)) {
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
          icon.src = `${dictionaryBase(dictionary.id)}?icon`;
        }
        header.prepend(icon);
        header.classList.add("with-icon");
      }

      section.append(header);
      definitions.appendChild(section);
      // The entry's frame is made when its section first opens (setExpanded).
      const page = { section, header, frame: null, label, dictionary, dictId: result.dict_id, query, requested: false };
      updateDefinitionLabel(page);
      setExpanded(page, expandAll || (opensFirst === null ? !pageSections.length : dictionary.id === opensFirst));
      if (dictionary.id === opensFirst && pageSections.length) firstOpened = section;
      pageSections.push(page);
      header.addEventListener("click", () => {
        if (section.classList.contains("collapsed")) {
          openSection(page);
          header.scrollIntoView({ block: "nearest" });
        } else {
          setExpanded(page, false);
        }
      });

      jumps.push({
        name: dictionaryFilename(dictionary.file),
        file: dictionary.file,
        go() {
          openSection(page);
          header.focus({ preventScroll: true });
          section.scrollIntoView({ block: "start" });
          lastDefinitionScroll = definitions.scrollTop;
        },
      });
    }
    renderJumpTree(jumpList, index => jumps[index].go());
    if (firstOpened && !expandAll) {
      firstOpened.scrollIntoView({ block: "start" });
      lastDefinitionScroll = definitions.scrollTop;
    }
    if (mobile) {
      sheetButton.textContent = `Dictionaries (${jumps.length})`;
      sheetButton.hidden = false;
    }
  }

  function setExpanded(page, expanded) {
    const { section, header, dictId, query } = page;
    section.classList.toggle("collapsed", !expanded);
    header.setAttribute("aria-expanded", String(expanded));
    if (!expanded || page.requested) return;
    page.requested = true;
    if (!page.frame) {
      const frame = document.createElement("iframe");
      frame.className = "dict-frame";
      frame.setAttribute("sandbox", "allow-scripts");
      frame.addEventListener("load", () => sendAppearance(frame));
      section.append(frame);
      entryFrames.set(frame.contentWindow, { frame, dictId });
      page.frame = frame;
      updateDefinitionLabel(page);
    }
    const { frame } = page;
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
    if (page.query !== "about") lastOpenedFile = page.dictionary.file;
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
    } else if (type === "swipe" && (value === 1 || value === -1)) {
      swiped(value);
    } else if (type === "history" && (value === 1 || value === -1)) {
      // Alt+Left or Alt+Right with the focus in the entry.
      if (dictionaryPanel.classList.contains("active")) keyHistory(value);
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
  // A sound that is missing or cannot be played is skipped silently.
  async function playSound(url, read) {
    const request = ++playRequest;
    try {
      audio.pause();
      const source = await audioBlobUrl(url, read);
      if (request !== playRequest) return;
      audio.src = source;
      await audio.play();
    } catch {}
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
    if (!mobile) input.focus();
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
    // Typing replaces any word still waiting to be looked up from the arrow keys.
    cancelMoves();
    browseGroups = false;
    showMobileIndex(true);
    clearTimeout(suggestTimer);
    suggestTimer = setTimeout(() => {
      suggestTimer = null;
      updateSuggestions();
    }, 80);
  });
  input.addEventListener("focus", () => {
    // Text in the search box is not a definition to look up.
    if (systemMenu()) selectionChanged(null, "");
  });
  input.addEventListener("keydown", event => {
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter" || event.code === "NumpadEnter") {
      event.preventDefault();
      search();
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
  const apple = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
  const typingIn = target => target instanceof Element && (target.isContentEditable ||
    target.matches("textarea, input:not([type=checkbox], [type=radio], [type=button], [type=submit], [type=reset], [type=range], [type=color], [type=file])"));
  // Alt+Left and Alt+Right, here or from an entry frame: Back and Forward, except under a
  // dialog.
  function keyHistory(delta) {
    if (!document.querySelector("dialog[open]")) goHistory(delta);
  }
  document.addEventListener("keydown", event => {
    if (!dictionaryPanel.classList.contains("active")) return;
    if (!event.altKey || (event.key !== "ArrowLeft" && event.key !== "ArrowRight")) return;
    // Text fields keep the keys for editing. The search box, which has the focus most of the
    // time on the desktop, keeps them only on Apple systems, where Option+arrows move by word.
    if (typingIn(event.target) && (event.target !== input || apple)) return;
    // Also under a dialog: a browser would go back a page.
    event.preventDefault();
    keyHistory(event.key === "ArrowLeft" ? -1 : 1);
  });
  // Called directly for Enter: requestSubmit() needs iOS 16.
  function search() {
    if (mobile && input.value.trim()) input.blur();
    lookup(input.value);
  }
  searchForm.addEventListener("submit", event => {
    event.preventDefault();
    search();
  });
  document.getElementById("dict-clear").addEventListener("click", () => {
    clearSearch();
    input.focus();
  });
  backButton.addEventListener("click", () => goHistory(-1));
  forwardButton.addEventListener("click", () => goHistory(1));
  mobileBack.addEventListener("click", () => goHistory(-1));
  recentButton.addEventListener("click", () => {
    renderHistory();
    historyDialog.showModal();
    historyList.querySelector(".history-word")?.focus();
  });
  // Clears all but the pinned words, which also stay in Back and Forward.
  historyClear.addEventListener("click", () => {
    removeFromHistory(word => !pinned.includes(word));
    renderHistory();
    historyDialog.querySelector(".settings-footer .primary").focus();
  });
  // A click on the backdrop closes it.
  historyDialog.addEventListener("click", event => {
    if (event.target === historyDialog) historyDialog.close();
  });
  mobileForward.addEventListener("click", () => goHistory(1));
  // Tapping Word index while it is shown goes back to the first word groups.
  showIndex.addEventListener("click", () => {
    if (dictionaryBody.classList.contains("show-word-index") && groupPath.length && !input.value.trim()) {
      openGroups([]);
    }
    showMobileIndex(true);
  });
  showDefinitions.addEventListener("click", () => showMobileIndex(false));
  sheetButton.addEventListener("click", () => {
    renderJumpTree(sheetList, index => {
      sheet.close();
      showMobileIndex(false);
      jumps[index].go();
    });
    sheet.showModal();
  });
  // A tap above the sheet closes it. Only a tap on the backdrop itself: folding folders makes
  // the sheet shorter, so a tap inside it can end up above its new top.
  sheet.addEventListener("click", event => {
    if (event.target === sheet && event.clientY < sheet.getBoundingClientRect().top) sheet.close();
  });
  chooseButton.addEventListener("click", () => chooseLibrary("choose_folder"));
  chooseFilesButton.addEventListener("click", () => chooseLibrary("choose_files"));
  // Web: files that arrived after the picker had counted as cancelled (backend.js).
  if (web) window.addEventListener("mdict-late-choice", () => chooseLibrary("late_choice"));
  aboutButton.addEventListener("click", showAbout);
  // Settings › About: the latest release (Check for updates), the sponsor pages, and what
  // MDict-RT is built with, opened in the browser. The app itself never goes online. The apps
  // open only the addresses open_project_page knows; the web version opens these.
  const ABOUT_LINKS = {
    releases: "https://github.com/jmazyar/MDict-RT/releases/latest",
    sponsor: "https://github.com/sponsors/jmazyar",
    paypal: "https://paypal.me/JMazyar",
    rust: "https://www.rust-lang.org/",
    tauri: "https://v2.tauri.app/",
    webassembly: "https://webassembly.org/",
  };
  // The day this build was made (YYYY-MM-DD), written into the page on the web.
  const buildDate = document.getElementById("build-date");
  const showBuildDate = date => {
    if (!/^\d{4}-\d{2}-\d{2}$/.test(date || "")) return;
    const day = new Date(`${date}T00:00:00Z`).toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric", timeZone: "UTC" });
    buildDate.textContent = `Built on ${day}`;
  };
  if (web) {
    const platform = document.getElementById("about-platform");
    platform.dataset.link = "webassembly";
    platform.style.setProperty("--badge", "#654ff0");
    platform.lastElementChild.textContent = "WebAssembly";
    showBuildDate(buildDate.dataset.date);
  } else {
    call("build_date").then(showBuildDate, () => {});
  }
  function openLink(link) {
    if (web) window.open(ABOUT_LINKS[link], "_blank", "noopener");
    else call("open_project_page", { page: link }).catch(error => setStatus(String(error)));
  }
  settingsDialog.addEventListener("click", event => {
    const link = event.target.closest?.("[data-link]")?.dataset.link;
    if (link in ABOUT_LINKS) openLink(link);
  });

  settingsButton.addEventListener("click", () => {
    settingsTheme.value = `${appearance.color}-${appearance.dark ? "dark" : "light"}`;
    settingsTextSize.value = String(appearance.text_size);
    settingsDictionaryName.value = appearance.show_filenames ? "filename" : "title";
    settingsTapLookup.checked = appearance.tap_lookup;
    // The first dictionary with the word, or a chosen one of those shown. Names that two
    // dictionaries share get their folder.
    const choices = (library?.dictionaries ?? []).filter(shown);
    const names = choices.map(dictionary => dictionaryFilename(dictionary.file));
    settingsOpenFirst.replaceChildren(new Option("First dictionary", ""), ...choices.map((dictionary, index) => {
      const name = names[index];
      const shared = names.indexOf(name) !== names.lastIndexOf(name);
      const option = new Option(shared ? `${name} (${listingFolders.get(dictionary.file)?.label ?? dictionary.file})` : name, dictionary.file);
      option.title = dictionary.file;
      return option;
    }));
    settingsOpenFirst.value = choices.some(dictionary => dictionary.file === appearance.open_first) ? appearance.open_first : "";
    openFirstChanged = false;
    settingsOpenLast.checked = appearance.open_last;
    settingsKeepHistory.checked = appearance.keep_history;
    for (const option of SEARCH_OPTIONS) searchSwitches[option].checked = appearance[option];
    orderFolders.checked = appearance.group_folders;
    settingsOrder.disabled = (library?.dictionaries.length ?? 0) < 2;
    orderItems = (library?.dictionaries ?? []).map(dictionary => ({
      file: dictionary.file,
      name: dictionaryFilename(dictionary.file),
      title: dictionary.title,
      entries: dictionary.entries,
      hidden: !shown(dictionary),
    }));
    orderSort.value = orderItems.every((item, index) => index === 0 || compareByFolder(orderItems[index - 1].file, item.file) <= 0)
      ? "path" : "";
    renderOrderList(orderItems[0]?.file ?? "");
    settingsDialog.returnValue = "";
    settingsDialog.showModal();
    // The end of a long folder path, with the folder's own name, is what is shown.
    folderLabel.scrollLeft = folderLabel.scrollWidth;
  });
  orderList.addEventListener("change", updateOrderButtons);
  orderFolders.addEventListener("change", () => {
    // The same place stays selected: the folder of the dictionary, or its first dictionary.
    const first = selectedOrderItems()[0]?.file ?? "";
    renderOrderList(byFolders() ? FOLDER_ROW + orderFolder(first) : first);
  });
  moveUpButton.addEventListener("click", () => moveOrderRow(-1));
  moveDownButton.addEventListener("click", () => moveOrderRow(1));
  hideButton.addEventListener("click", () => {
    const items = selectedOrderItems();
    const hide = !items.every(item => item.hidden);
    for (const item of items) item.hidden = hide;
    renderOrderList();
  });
  orderSort.addEventListener("change", () => {
    const sort = orderSort.value;
    if (!sort) return;
    const direction = sort.endsWith("-desc") ? -1 : 1;
    orderItems.sort((a, b) => {
      if (sort === "path") return compareByFolder(a.file, b.file);
      if (sort.startsWith("filename")) return direction * compareNames(filename(a.file), filename(b.file));
      if (sort.startsWith("entries")) return direction * (b.entries - a.entries);
      return direction * compareNames(a.title, b.title);
    });
    // With folders shown, the folders follow their first dictionary in the new order.
    renderOrderList();
  });
  settingsDialog.addEventListener("close", async () => {
    if (settingsDialog.returnValue !== "save") return;
    const files = orderItems.map(item => item.file);
    const hidden = orderItems.filter(item => item.hidden).map(item => item.file);
    const folder = files.length > 1 ? currentFolder : null;
    const next = {
      dark: settingsTheme.value.endsWith("-dark"),
      color: settingsTheme.value.split("-")[0],
      text_size: Number(settingsTextSize.value),
      show_filenames: settingsDictionaryName.value === "filename",
      tap_lookup: settingsTapLookup.checked,
      group_folders: orderFolders.checked,
      // A dictionary chosen in another library is kept unless the choice is changed here.
      open_first: openFirstChanged ? settingsOpenFirst.value : appearance.open_first,
      open_last: settingsOpenLast.checked,
      keep_history: settingsKeepHistory.checked,
      ...Object.fromEntries(SEARCH_OPTIONS.map(option => [option, searchSwitches[option].checked])),
    };
    try {
      await call("save_preferences", { appearance: next, folder, files, hidden });
    } catch (error) {
      setStatus(String(error));
      return;
    }
    const indexChanged = INDEX_OPTIONS.some(option => next[option] !== appearance[option]);
    const anywhereChanged = next.search_anywhere !== appearance.search_anywhere;
    const keepHistory = next.keep_history && !appearance.keep_history;
    applyAppearance(next);
    // Turned on: the words of this session are kept from now on. Turned off, saving the
    // settings already forgot them.
    if (keepHistory) saveHistory();
    // The word index is made again with the new options; that also applies the saved order
    // and hidden dictionaries.
    if (indexChanged && library && currentSource) {
      openLibrary(currentSource, { reopen: true });
      return;
    }
    if (anywhereChanged) updateSuggestions();
    const opened = library;
    if (!folder || !opened || currentFolder !== folder) return;
    const hiddenChanged = hidden.length !== hiddenFiles.size || hidden.some(file => !hiddenFiles.has(file));
    if (hiddenChanged) {
      hiddenFiles = new Set(hidden);
      await call("set_hidden_dictionaries", {
        ids: library.dictionaries.filter(dictionary => !shown(dictionary)).map(dictionary => dictionary.id),
      }).catch(error => setStatus(String(error)));
      // Another library may have opened meanwhile.
      if (library !== opened) return;
      groupPath = [];
      wordPaths.clear();
      topGroups.clear();
      groupCache.clear();
      fillIndexDictionaries();
      updateSuggestions();
    }
    if (!hiddenChanged && library.dictionaries.every((dictionary, index) => dictionary.file === files[index])) return;
    applyDictionaryOrder(files);
    // Lookups leave hidden dictionaries out, so the open word is looked up again.
    const shownWord = currentPage?.title ?? missingWord;
    if (hiddenChanged && shownWord && !showingAbout) {
      lookup(shownWord, { record: false, keepInput: true });
      return;
    }
    if (hiddenChanged && showingAbout) {
      showAbout();
      return;
    }
    if (currentPage) {
      const { title, results, query } = currentPage;
      renderPages(title, results, query);
    } else if (!missingWord) {
      showWelcome();
    }
  });
  expandButton.addEventListener("click", () => setAllExpanded(true));
  collapseButton.addEventListener("click", () => setAllExpanded(false));

  // ---------------------------------------------------------------- startup

  (async () => {
    // Asked together, so startup does not wait for one answer after another.
    const appearance = call("get_appearance").catch(() => null);
    const savedHistory = call("get_history").catch(() => []);
    const savedFolder = call("saved_folder").catch(() => null);
    // Phones have no saved files: the command fails there, and the answer is not used.
    const savedFiles = web ? Promise.resolve([]) : call("saved_files").catch(() => []);
    mobile = await Promise.resolve(mobileApp).catch(() => false);
    applyAppearance(await appearance);
    restoreHistory(await savedHistory);
    if (mobile && !web) chooseFilesButton.hidden = true;
    // Words typed while the dictionaries load are looked up when they are ready.
    if (!mobile) input.focus();
    const files = mobile ? [] : await savedFiles;
    const saved = files.length ? files : await savedFolder;
    if (saved) {
      const opening = openLibrary(saved);
      // Phones open the keyboard right away: a word can be typed while the dictionaries load,
      // and it is looked up when they are ready.
      if (mobile && !web) call("focus_startup_lookup").catch(() => {});
      await opening;
      // Android starts from the folder's saved listing, then lists it again: dictionaries
      // added or removed since then are picked up by opening the library once more. This
      // also runs when the saved listing could not be opened, such as after a rename.
      if (mobile && !web) {
        const opened = openRequest;
        call("check_linked_folder").then(changed => {
          if (changed && opened === openRequest) openLibrary(currentFolder || saved);
        }, () => {});
      }
    } else {
      loadingLibrary = false;
      placeLibraryControls();
      aboutButton.disabled = false;
      showWelcome();
    }
    const shared = mobile && !web ? await call("external_word").catch(() => null) : null;
    if (shared && window.mdictExternalLookup(shared)) return;
    if (!mobile) input.focus();
    // Again once loaded, in case the page could not take the focus that early; not when a
    // word was already typed and looked up meanwhile.
    else if (!web && saved && library?.dictionaries.length && !input.value.trim()) {
      await call("focus_startup_lookup").catch(() => {
        if (document.activeElement === document.body) input.focus();
      });
    }
  })();
})();
