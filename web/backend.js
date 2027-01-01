const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
let requestId = 0;
const pending = new Map();
let workerError;
worker.onmessage = ({ data: { id, result, error } }) => {
  const request = pending.get(id);
  if (!request) return;
  pending.delete(id);
  if (error) request.reject(new Error(error));
  else request.resolve(result);
};
worker.onerror = event => {
  workerError = new Error(event.message || "The dictionary reader could not start.");
  for (const { reject } of pending.values()) reject(workerError);
  pending.clear();
};

function call(command, ...args) {
  if (workerError) return Promise.reject(workerError);
  return new Promise((resolve, reject) => {
    const id = ++requestId;
    pending.set(id, { resolve, reject });
    worker.postMessage({ id, command, args });
  });
}

const folderInput = document.getElementById("web-folder-input");
const filesInput = document.getElementById("web-files-input");
const chooseButton = document.getElementById("choose-folder");
const chooseFilesButton = document.getElementById("choose-files");
let candidate = null;
let current = null;
// From the moment a choice starts until its library has opened or failed (`choosing`, then
// `opening`): neither `candidate` nor `current` says so all that time, and a new release must
// not reload the page then.
let choosing = false;
let opening = 0;

if (!("webkitdirectory" in folderInput)) {
  chooseButton.textContent = "Choose files…";
  chooseFilesButton.hidden = true;
}

const isDictionary = file => /\.mdx$/i.test(file.name);

// A page cannot read files that were not selected, so .mdd files chosen on their own
// join the individual files that are already open.
function selectFiles(files) {
  if (!files.some(isDictionary)) {
    if (!current?.picked) throw new Error("Select at least one .mdx file, together with its matching .mdd files.");
    const merged = new Map([...current.files, ...files].map(file => [file.name.toLowerCase(), file]));
    files = [...merged.values()];
  }
  return { files, folder: "Selected files", picked: true };
}

function takeFiles(files) {
  const folder = files[0].webkitRelativePath.split("/")[0];
  candidate = folder ? { files, folder } : selectFiles(files);
  return candidate.folder;
}

// Files that arrived after the picker had already counted as cancelled (see `returned`): the
// page is told, and opens them through `late_choice`.
let lateFiles = null;
let stopLate = null;

function takeLate() {
  const files = lateFiles;
  lateFiles = null;
  if (!files) return null;
  choosing = true;
  try {
    return takeFiles(files);
  } catch (error) {
    choosing = false;
    throw error.message;
  }
}

function choose(input) {
  choosing = true;
  stopLate?.();
  lateFiles = null;
  return new Promise((resolve, reject) => {
    let settled = false;
    function done() {
      if (settled) return;
      settled = true;
      input.removeEventListener("change", done);
      input.removeEventListener("cancel", done);
      removeEventListener("focus", returned);
      const files = Array.from(input.files);
      input.value = "";
      if (!files.length) {
        choosing = false;
        resolve(null);
        return;
      }
      try {
        // Still choosing: the page opens the choice next.
        resolve(takeFiles(files));
      } catch (error) {
        choosing = false;
        reject(error.message);
      }
    }
    // Browsers without the picker's cancel event (Safari before 16.4, Chrome before 113, which
    // still have `oncancel` from <dialog>): the page gets the focus back, and a choice has
    // usually had time to arrive by then. One that comes later still opens.
    function returned() {
      setTimeout(() => {
        if (settled || input.files.length) return;
        done();
        function late() {
          stopLate();
          const files = Array.from(input.files);
          input.value = "";
          if (!files.length) return;
          lateFiles = files;
          dispatchEvent(new Event("mdict-late-choice"));
        }
        stopLate = () => {
          input.removeEventListener("change", late);
          stopLate = null;
        };
        input.addEventListener("change", late);
      }, 1000);
    }
    input.addEventListener("change", done);
    input.addEventListener("cancel", done);
    addEventListener("focus", returned);
    input.click();
  });
}

function readList(name, folder) {
  try {
    return JSON.parse(localStorage.getItem(`mdict-web-${name}:${folder}`)) || [];
  } catch {
    return [];
  }
}

async function open(folder) {
  opening++;
  choosing = false;
  try {
    return await openSelection(folder);
  } finally {
    opening--;
  }
}

async function openSelection(folder) {
  const selection = candidate || current;
  candidate = null;
  if (!selection || selection.folder !== folder) throw new Error("Select the dictionary folder again.");
  // What searches ignore, from Settings › Searching; the app reads them from its settings.
  let appearance = {};
  try { appearance = methods.get_appearance() ?? {}; } catch {}
  const library = await call("open", selection.files, {
    punctuation: appearance.ignore_punctuation !== false,
    accents: appearance.ignore_accents !== false,
    chinese: appearance.chinese_variants === true,
  });
  current = selection;
  assetCache.clear();
  assetCacheSize = 0;
  const missing_resources = selection.picked
    ? library.dictionaries.filter(item => !item.resource_files).map(item => item.title) : [];
  const hidden_dictionaries = readList("hidden", folder);
  await call("hide", library.dictionaries.filter(item => hidden_dictionaries.includes(item.file)).map(item => item.id));
  return { ...library, dictionary_order: readList("order", folder), hidden_dictionaries, missing_resources };
}

const methods = {
  choose_folder: () => choose("webkitdirectory" in folderInput ? folderInput : filesInput),
  choose_files: () => choose(filesInput),
  late_choice: () => takeLate(),
  saved_folder: () => null,
  open_folder: ({ path }) => open(path),
  suggest_words: ({ prefix, limit, dictionary, anywhere }) => call("suggest", prefix, limit, dictionary, anywhere === true),
  browse_words: ({ from, forward, limit, dictionary }) => call("browse", from, forward, limit ?? 100, dictionary),
  index_groups: ({ prefix, dictionary }) => call("groups", prefix, dictionary),
  similar_words: ({ word, limit }) => call("similar", word, limit ?? 8),
  lookup_word: ({ word, also }) => call("lookup", word, also ?? []),
  get_appearance: () => JSON.parse(localStorage.getItem("mdict-web-appearance")),
  set_hidden_dictionaries: ({ ids }) => call("hide", ids),
  // The history is kept like the appearance, unless Settings turned it off.
  // Pinned words are kept even with the history turned off.
  get_history: () => {
    const kept = JSON.parse(localStorage.getItem("mdict-web-appearance"))?.keep_history !== false;
    return {
      words: kept ? JSON.parse(localStorage.getItem("mdict-web-history")) || [] : [],
      pinned: JSON.parse(localStorage.getItem("mdict-web-pinned")) || [],
    };
  },
  save_history: ({ words, pinned }) => {
    localStorage.setItem("mdict-web-pinned", JSON.stringify(pinned.slice(0, 500)));
    if (JSON.parse(localStorage.getItem("mdict-web-appearance"))?.keep_history === false) return;
    localStorage.setItem("mdict-web-history", JSON.stringify(words.slice(-500)));
  },
  save_preferences: ({ appearance, folder, files, hidden }) => {
    if (appearance?.keep_history === false) localStorage.removeItem("mdict-web-history");
    if (folder) localStorage.setItem(`mdict-web-order:${folder}`, JSON.stringify(files));
    if (folder) localStorage.setItem(`mdict-web-hidden:${folder}`, JSON.stringify(hidden ?? []));
    localStorage.setItem("mdict-web-appearance", JSON.stringify(appearance));
  },
};

function dataUrl(blob) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

// Sounds a dictionary plays from a website, downloaded with Dictionary Tools as online/<server>/<path>.
const ONLINE_SOUND = /^(?:sound:\/\/)?https?:\/\/([a-z0-9.-]+)(?::\d+)?(\/[^?#]*\.(?:mp3|wav|ogg|oga|m4a|aac|spx))(?:[?#].*)?$/i;

const assetRoot = new URL("https://mdict.invalid/");
function localPath(value, from = "") {
  try {
    const online = ONLINE_SOUND.exec(value.trim());
    if (online) return decodeURIComponent(`online/${online[1].toLowerCase()}${online[2]}`);
    const base = new URL(from.split("/").map(encodeURIComponent).join("/"), assetRoot);
    const path = value.trim().replaceAll("\\", "/").replace(/^file:\/+/i, "./");
    const url = new URL(path, base);
    return url.origin === assetRoot.origin ? decodeURIComponent(url.pathname.slice(1)) : null;
  } catch {
    return null;
  }
}

// Dictionary scripts often open an entry with location.href = "entry://word", which a web
// view does not follow: such assignments call the entry frame's __mdictHref and __mdictGo
// instead (the same rules as redirect_navigation in protocol.rs).
const NAVIGATION_TARGET = String.raw`(^|[^\w$.\-?&])(?:(?:window|self|document|top|parent)\s*\.\s*)?location`;
const NAVIGATION_ASSIGN = new RegExp(NAVIGATION_TARGET + String.raw`(?:\s*\.\s*href)?\s*=([^=>])`, "gm");
const NAVIGATION_CALL = new RegExp(NAVIGATION_TARGET + String.raw`\s*\.\s*(?:assign|replace)\s*\(`, "gm");
function redirectNavigation(text) {
  if (!text.includes("location")) return text;
  return text.replace(NAVIGATION_ASSIGN, (match, lead, next, offset) => {
    // `var location = …` declares a variable of the script's own.
    const before = text.slice(Math.max(0, offset - 16), offset + lead.length).trimEnd();
    return /(?:^|[^\w$])(?:var|let|const)$/.test(before) ? match : `${lead}__mdictHref=${next}`;
  }).replace(NAVIGATION_CALL, "$1__mdictGo(");
}
// In an entry only scripts, on… attributes and javascript: links change, so text that shows
// code reads as written.
const ENTRY_CODE = /<script\b[^>]*>[\s\S]*?<\/script\s*>|\son[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)|\shref\s*=\s*(?:"\s*javascript:[^"]*"|'\s*javascript:[^']*')/gi;
function redirectEntryNavigation(html) {
  return html.includes("location") ? html.replace(ENTRY_CODE, redirectNavigation) : html;
}

// Embedded data is kept whatever its type: dictionaries often embed fonts as
// application/x-font-woff or similar. The entry frame's policy decides what it may load.
function inlineAsset(value) {
  return /^data:[a-z0-9+.-]+\/[a-z0-9+.-]+[;,]/i.test(value.trim());
}

// Files and stylesheets already turned into data URLs are reused by later entries. The least
// recently used are dropped beyond the budget (in characters), and missing files are not kept.
const ASSET_BUDGET = 48 * 1024 * 1024;
const assetCache = new Map();
let assetCacheSize = 0;

function cachedAsset(key, load) {
  const hit = assetCache.get(key);
  if (hit) {
    assetCache.delete(key);
    assetCache.set(key, hit);
    return hit.value;
  }
  const entry = { size: 0 };
  entry.value = load().catch(() => "").then(url => {
    if (assetCache.get(key) !== entry) return url;
    if (!url) {
      assetCache.delete(key);
      return url;
    }
    entry.size = url.length;
    assetCacheSize += entry.size;
    for (const [oldKey, old] of assetCache) {
      if (assetCacheSize <= ASSET_BUDGET || old === entry) break;
      assetCacheSize -= old.size;
      assetCache.delete(oldKey);
    }
    return url;
  });
  assetCache.set(key, entry);
  return entry.value;
}

function pageAssets(id) {
  function asset(value, from = "") {
    if (inlineAsset(value)) return Promise.resolve(value);
    const path = localPath(value, from);
    if (!path) return Promise.resolve("");
    return cachedAsset(`${id}\n${path}`,
      () => call("resource", id, path).then(blob => blob ? dataUrl(blob) : ""));
  }

  async function replaceAsync(text, expression, replacement) {
    const matches = Array.from(text.matchAll(expression));
    const values = await Promise.all(matches.map(replacement));
    let offset = 0;
    let output = "";
    for (const [i, match] of matches.entries()) {
      output += text.slice(offset, match.index) + values[i];
      offset = match.index + match[0].length;
    }
    return output + text.slice(offset);
  }

  async function css(text, from = "", ancestors = new Set()) {
    // Most styles, such as the style="" of each element, load nothing.
    if (!/url\(|@import/i.test(text)) return text;
    const imports = [];
    const placeholder = () => `/*mdict-import-${imports.length - 1}*/`;
    // Process imports before asset URLs so nested styles resolve their own relative paths.
    text = text.replace(/@import\s+(?:url\(\s*["']?([^"')]+)["']?\s*\)|"([^"]+)"|'([^']+)')([^;]*);/gi,
      (_, unquoted, double, single, conditions) => {
        imports.push({ path: unquoted || double || single, conditions });
        return placeholder();
      });
    text = await replaceAsync(text, /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)]*))\s*\)/gi,
      async ([, double, single, unquoted]) => {
        const path = (double ?? single ?? unquoted).trim();
        if (path.startsWith("#")) return `url(${JSON.stringify(path)})`;
        const url = await asset(path, from);
        return url ? `url(${JSON.stringify(url)})` : 'url("")';
      });
    return replaceAsync(text, /\/\*mdict-import-(\d+)\*\//g, async ([, index]) => {
      const item = imports[index];
      if (!item) return "";
      const url = await stylesheet(item.path, from, ancestors);
      return url ? `@import url(${JSON.stringify(url)})${item.conditions};` : "";
    });
  }

  function stylesheet(value, from = "", ancestors = new Set()) {
    const path = localPath(value, from);
    if (!path || ancestors.has(path) || ancestors.size >= 8) return Promise.resolve("");
    return cachedAsset(`${id}\ncss:${path}`, async () => {
      const blob = await call("resource", id, path);
      if (!blob) return "";
      const text = await css(await blob.text(), path, new Set([...ancestors, path]));
      return dataUrl(new Blob([text], { type: "text/css" }));
    });
  }
  function script(value) {
    const path = localPath(value);
    if (!path) return Promise.resolve("");
    return cachedAsset(`${id}\njs:${path}`, async () => {
      const blob = await call("resource", id, path);
      return blob ? dataUrl(new Blob([redirectNavigation(await blob.text())], { type: "text/javascript" })) : "";
    });
  }
  return { asset, css, stylesheet, script };
}

// Runs inside an entry before its own scripts. Selected files have no URLs, so when a script
// points an element at a dictionary file, this asks the page for that file's contents.
function entryResources() {
  const ORIGINAL = "data-mdict-src";
  const base = new URL("./", document.baseURI);
  const pending = new Map();
  const loading = new WeakSet();
  const { getAttribute, setAttribute, removeAttribute } = Element.prototype;
  const tags = "img, audio, video, source, script";
  let requests = 0;

  function localPath(value) {
    const path = String(value).trim().replaceAll("\\", "/").replace(/^file:\/+/i, "");
    if (!path) return null;
    // Sounds downloaded with Dictionary Tools (see ONLINE_SOUND).
    const online = /^https?:\/\/([a-z0-9.-]+)(?::\d+)?(\/[^?#]*\.(?:mp3|wav|ogg|oga|m4a|aac|spx))(?:[?#].*)?$/i.exec(path);
    if (online) return `online/${online[1].toLowerCase()}${online[2]}`;
    try {
      const url = new URL(path.replace(/^\/(?!\/)/, ""), base);
      if (url.origin !== base.origin) return null;
      return url.href.startsWith(base.href) ? url.pathname.slice(base.pathname.length) : url.pathname.slice(1);
    } catch {
      return null;
    }
  }

  function assign(element, value) {
    const path = localPath(value);
    if (!path) {
      removeAttribute.call(element, ORIGINAL);
      setAttribute.call(element, "src", value);
      return;
    }
    setAttribute.call(element, ORIGINAL, value);
    loading.add(element);
    const id = ++requests;
    pending.set(id, url => {
      if (getAttribute.call(element, ORIGINAL) !== String(value)) return;
      loading.delete(element);
      setAttribute.call(element, "src", url || "data:,");
    });
    parent.postMessage({ type: "resource", value: { id, path } }, "*");
  }

  window.addEventListener("message", event => {
    if (event.source !== parent || event.data?.type !== "resource") return;
    const { id, url } = event.data.value;
    pending.get(id)?.(url);
    pending.delete(id);
  });

  for (const type of [HTMLImageElement, HTMLMediaElement, HTMLSourceElement, HTMLScriptElement]) {
    const native = Object.getOwnPropertyDescriptor(type.prototype, "src");
    Object.defineProperty(type.prototype, "src", {
      ...native,
      // Scripts often check the current file name, such as plus.png, before switching it.
      get() {
        const original = getAttribute.call(this, ORIGINAL);
        return original === null ? native.get.call(this) : new URL(localPath(original), base).href;
      },
      set(value) { assign(this, value); },
    });
    type.prototype.getAttribute = function (name) {
      const original = String(name).toLowerCase() === "src" ? getAttribute.call(this, ORIGINAL) : null;
      return original ?? getAttribute.call(this, name);
    };
    type.prototype.setAttribute = function (name, value) {
      if (String(name).toLowerCase() === "src") assign(this, value);
      else setAttribute.call(this, name, value);
    };
  }
  window.Audio = function (src) {
    const audio = document.createElement("audio");
    audio.preload = "auto";
    if (src !== undefined) audio.src = src;
    return audio;
  };
  // So `x instanceof Audio` still holds for audio elements.
  window.Audio.prototype = HTMLAudioElement.prototype;

  // Markup added by scripts bypasses the setters above.
  new MutationObserver(changes => {
    for (const { addedNodes } of changes) {
      for (const node of addedNodes) {
        if (node.nodeType !== Node.ELEMENT_NODE) continue;
        for (const element of [node, ...node.querySelectorAll(tags)]) {
          const value = element.matches(tags) && getAttribute.call(element, "src");
          if (value && localPath(value)) assign(element, value);
        }
      }
    }
  }).observe(document, { childList: true, subtree: true });
  window.addEventListener("error", event => {
    if (loading.has(event.target)) event.stopImmediatePropagation();
  }, true);
}

const entryAssets = new WeakMap();
window.addEventListener("message", async event => {
  const assets = entryAssets.get(event.source);
  if (!assets || event.origin !== "null" || event.data?.type !== "resource") return;
  const { id, path } = event.data.value ?? {};
  if (typeof path !== "string" || path.length > 8192) return;
  // Scripts get the same navigation rewrite as those in the entry itself.
  const url = await (/\.js$/i.test(path) ? assets.script(path) : assets.asset(path));
  event.source.postMessage({ type: "resource", value: { id, url } }, "*");
});

// Entry scripts run in a sandboxed frame with no network access. Files are inlined because
// they have no URLs of their own.
async function prepareEntry(html, { asset, css, stylesheet, script }) {
  const template = document.createElement("template");
  template.innerHTML = redirectEntryNavigation(html);
  template.content.querySelectorAll("base, meta, iframe, frame, object, embed, applet, noscript").forEach(el => el.remove());
  await Promise.all(Array.from(template.content.querySelectorAll("*"), async element => {
    for (const { name } of Array.from(element.attributes)) {
      if (["nonce", "srcdoc", "srcset", "ping", "action", "formaction", "target", "autofocus", "autoplay"].includes(name)) {
        element.removeAttribute(name);
      }
    }
    if (element.localName === "style") {
      // The entry's policy allows inline styles; the text cannot end its element early.
      element.textContent = (await css(element.textContent)).replace(/<\/style/gi, "<\\/style");
    } else if (element.localName === "link") {
      const url = element.rel.toLowerCase() === "stylesheet" ? await stylesheet(element.getAttribute("href") || "") : "";
      if (url) {
        const link = document.createElement("link");
        link.rel = "stylesheet";
        link.href = url;
        if (element.media) link.media = element.media;
        element.replaceWith(link);
      } else {
        element.remove();
      }
    } else if (element.localName === "image") {
      for (const name of ["href", "xlink:href"]) {
        const value = element.getAttribute(name);
        if (value) element.setAttribute(name, await asset(value));
      }
    }
    for (const attr of ["src", "poster", "background"]) {
      const value = element.getAttribute(attr);
      element.removeAttribute(attr);
      if (!value || (attr === "src" && !["img", "audio", "video", "source", "track", "script", "input"].includes(element.localName))) continue;
      const url = await (element.localName === "script" && !inlineAsset(value) ? script(value) : asset(value));
      if (url) element.setAttribute(attr, url);
      if (attr === "src") element.setAttribute("data-mdict-src", value);
    }
    if (element.hasAttribute("style")) element.setAttribute("style", await css(element.getAttribute("style")));
  }));
  return template.innerHTML;
}

// Fetched at once, so the first definition does not wait for it. A failed fetch is tried again.
let frameTemplate;
function loadFrameTemplate() {
  frameTemplate ||= fetch(new URL("./entry-frame.html", import.meta.url)).then(response => {
    if (!response.ok) throw new Error("Could not load the entry layout.");
    return response.text();
  }).catch(error => {
    // Tried again on the next entry.
    frameTemplate = null;
    throw error;
  });
  return frameTemplate;
}
loadFrameTemplate().catch(() => {});

async function renderEntry(frame, id, query) {
  const word = query === "about" ? null : new URLSearchParams(query).get("entry");
  const templateLoad = loadFrameTemplate();
  const [html, template] = await Promise.all([call("page", id, word), templateLoad]);
  const policy = `default-src 'none'; script-src 'unsafe-inline' data:; img-src data:; media-src data:; style-src 'unsafe-inline' data:; font-src data:; base-uri 'none'; form-action 'none'`;
  const head = template.replace("<head>", `<head><meta http-equiv="Content-Security-Policy" content="${policy}"><script>(${entryResources})()</script>`)
    .replace('<base href="./">', "");
  // A frame removed by a newer lookup needs no more work.
  if (!frame.isConnected) return;
  const assets = pageAssets(id);
  entryAssets.set(frame.contentWindow, assets);
  const body = await prepareEntry(html, assets);
  if (frame.isConnected) frame.srcdoc = head + body + "</body></html>";
}

window.mobileApp = Promise.resolve(matchMedia("(max-width: 700px)").matches).then(compact => {
  document.body.classList.toggle("mobile-app", compact);
  return compact;
});

window.mdictWeb = {
  async invoke(command, args) { return methods[command](args); },
  renderEntry,
  getResource: (id, path) => call("resource", id, path),
};

// Installing as an app. A browser opens its install dialog only from a click inside the page:
// the Install buttons use it where the browser offers it (Chrome, Edge), and the dialog lists
// the steps for the others. The README's install link opens the site with ?install, which
// opens that dialog.
const installButton = document.getElementById("web-install");
const installDialog = document.getElementById("install-dialog");
const installNow = document.getElementById("install-now");
let installPrompt = null;
const installed = () => matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
installButton.hidden = installed();
addEventListener("beforeinstallprompt", event => {
  event.preventDefault();
  installPrompt = event;
  installNow.hidden = false;
});
async function install() {
  const prompt = installPrompt;
  // The browser lets each prompt be used once.
  installPrompt = null;
  installNow.hidden = true;
  installDialog.close();
  prompt.prompt();
  await prompt.userChoice.catch(() => {});
}
installButton.addEventListener("click", () => installPrompt ? install() : installDialog.showModal());
installNow.addEventListener("click", () => installPrompt && install());
// The installed app asks the browser not to clear its saved files when space runs low.
const keepFiles = () => navigator.storage?.persist?.().catch(() => {});
if (installed()) keepFiles();
addEventListener("appinstalled", () => { installButton.hidden = true; installDialog.close(); keepFiles(); });
// Opened again once if the page reloads into a new release while it is open (below).
const reopen = sessionStorage.getItem("mdict-install");
sessionStorage.removeItem("mdict-install");
if (new URLSearchParams(location.search).has("install") || reopen) {
  history.replaceState(null, "", location.pathname + location.hash);
  if (!installed()) installDialog.showModal();
}

// The dictionary UI expects its backend to be installed before startup.
// Installed as an app (PWA), the site's files are kept for offline use (sw.js, made by
// build.mjs). Service workers need a secure http(s) page.
// A page opened from the saved files is of the release saved before; a newer one is fetched in
// the background and takes over. With no dictionaries chosen or being chosen, the page reloads
// into it at once; otherwise the new release shows the next time the page opens.
if ("serviceWorker" in navigator && window.isSecureContext && location.protocol.startsWith("http")) {
  const before = navigator.serviceWorker.controller;
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (!before || current || candidate || choosing || opening) return;
    if (installDialog.open) sessionStorage.setItem("mdict-install", "1");
    location.reload();
  });
  navigator.serviceWorker.register("./sw.js").catch(() => {});
}

await import("./dictionary.js");

// Phones: the browser's Back (the Android back gesture) steps back inside the page, as in the
// app, through one extra history entry (the guard). When the page has nothing to close, the
// browser goes back. The guard is added only when the page is not already on it (after a
// reload it still is), and again at the next tap or key press: after a Back that found nothing
// to close and had nowhere to go, and at the first one after loading, as Chrome may skip
// an entry added before the user touched the page.
if (typeof window.mdictBack === "function" && await window.mobileApp) {
  const guard = () => {
    if (!history.state?.mdictGuard) history.pushState({ mdictGuard: true }, "");
  };
  const armed = () => {
    removeEventListener("pointerdown", armed, true);
    removeEventListener("keydown", armed, true);
    guard();
  };
  const arm = () => {
    addEventListener("pointerdown", armed, true);
    addEventListener("keydown", armed, true);
  };
  guard();
  arm();
  addEventListener("popstate", event => {
    // Forward onto the guard again: nothing to do.
    if (event.state?.mdictGuard) return;
    if (window.mdictBack()) guard();
    else {
      arm();
      history.back();
    }
  });
}
