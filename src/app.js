const invoke = (...args) => window.__TAURI__.core.invoke(...args);
// Guessed at once, so phones do not first draw the desktop layout; the app's answer decides.
document.body.classList.toggle("mobile-app", /Android|iPhone|iPad|iPod/i.test(navigator.userAgent));
const mobileApp = invoke("is_mobile_app").catch(() => false).then(mobile => {
  document.body.classList.toggle("mobile-app", mobile);
  return mobile;
});
const queryInput = document.getElementById("query");
const matchesElement = document.getElementById("matches");
const summaryElement = document.getElementById("summary");
const variantInput = document.getElementById("variant");
const categoryElement = document.getElementById("categories");
const keyboardElement = document.getElementById("keyboard");
const keyboardHeading = document.getElementById("keyboard-heading");
const READY = "Type components above, or pick them below.";
const blockNames = ["BMP","ExA","ExB","ExC","ExD","ExE","ExF","ExG","ExH","CMP","SUP","OTH"];
const enabledBlocks = new Set(blockNames);
let categories = [];
let debounceTimer;
let searchRequest = 0;
// The most characters a search lists, and how many are asked for: more than that, since
// those no installed font can show are left out.
const MAX_MATCHES = 99;
const ASKED_MATCHES = 400;

async function search() {
  const query = queryInput.value.trim();
  // A slower earlier search must not overwrite the results of a later one.
  const request = ++searchRequest;
  if (!query) {
    matchesElement.replaceChildren();
    summaryElement.textContent = READY;
    return;
  }
  // An empty list means every block to the backend, so it is not sent.
  if (!enabledBlocks.size) {
    matchesElement.replaceChildren();
    summaryElement.textContent = "Choose at least one Unicode block.";
    return false;
  }
  let response;
  try {
    response = await invoke("search_components", {
      query,
      variant: variantInput.checked,
      enabledBlocks: [...enabledBlocks],
      limit: ASKED_MATCHES
    });
  } catch (error) {
    if (request === searchRequest) summaryElement.textContent = `Search failed: ${error}`;
    return false;
  }
  if (request !== searchRequest) return false;
  renderMatches(response.matches, query, response.elapsed_ms);
  return true;
}

function renderMatches(matches, query, elapsedMs) {
  // Characters no installed font has would only be empty boxes, so they are left out.
  const visible = matches.filter(result => hasGlyph(result.word));
  const hidden = matches.length - visible.length;
  // More than shown, or the backend stopped at its limit before enough could be shown.
  const more = visible.length > MAX_MATCHES;
  const cut = !more && matches.length >= ASKED_MATCHES;
  matchesElement.replaceChildren(...visible.slice(0, MAX_MATCHES).map(result => {
    const button = characterButton("match", result.word, `Components: ${result.minimum_components || result.components}`);
    button.dataset.block = result.block;
    return button;
  }));
  const count = more ? `more than ${MAX_MATCHES}` : cut ? `at least ${visible.length}` : visible.length;
  summaryElement.textContent =
    `“${query}”: ${count} character${count === 1 ? "" : "s"}` +
    (hidden && !more && !cut ? `, and ${hidden} that no font on this computer can show` : "") +
    ` (${elapsedMs / 1000} s)`;
}

function appendComponent(component) {
  queryInput.value += component;
  queryInput.focus();
  search();
}

async function decompose() {
  const word = queryInput.value.trim();
  if (!word) return;
  let result;
  try {
    result = await invoke("decompose", { word });
    if (result) queryInput.value = result;
  } catch (error) {
    summaryElement.textContent = String(error);
    return;
  }
  // Only when this search finished and nothing newer replaced it.
  if (await search() && (!result || result === word)) summaryElement.textContent += " These are already basic components.";
}

// Characters that no installed font has, such as the table's own components in the private
// use area, are left out instead of being shown as empty boxes: each is drawn on a canvas and
// compared with a character that no font has. Where the system draws a different
// missing-character box per block (macOS), they still show as boxes.
const glyphContext = Object.assign(document.createElement("canvas"), { width: 40, height: 40 })
  .getContext("2d", { willReadFrequently: true });
const glyphs = new Map();
let missingGlyph = null;
function drawGlyph(text) {
  glyphContext.clearRect(0, 0, 40, 40);
  glyphContext.fillText(text, 4, 32);
  return glyphContext.getImageData(0, 0, 40, 40).data;
}
function hasGlyph(text) {
  if (!glyphContext) return true;
  if (!missingGlyph) {
    const font = getComputedStyle(document.querySelector(".components")).getPropertyValue("--cjk-font").replace(/\s+/g, " ").trim();
    glyphContext.font = `28px ${font || "serif"}`;
    missingGlyph = drawGlyph("\u{10FFFD}");
  }
  if (!glyphs.has(text)) {
    const drawn = drawGlyph(text);
    let same = true;
    for (let at = 3; at < drawn.length && same; at += 4) same = drawn[at] === missingGlyph[at];
    glyphs.set(text, !same);
  }
  return glyphs.get(text);
}
function characterButton(className, text, title = "") {
  const button = document.createElement("button");
  button.type = "button";
  button.className = className;
  button.textContent = text;
  if (title) button.title = title;
  return button;
}

async function loadKeyboard() {
  categories = await invoke("get_keyboard");
  categoryElement.replaceChildren(...categories.map((category, index) => {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "category";
    button.textContent = category.name;
    button.dataset.index = String(index);
    return button;
  }));
  selectCategory(0);
}

function splitKeyboardGroups(category) {
  return (category.groups || []).map(group => [...group].filter(ch => ch !== ","));
}

function selectCategory(index) {
  for (const button of categoryElement.children) {
    if (Number(button.dataset.index) === index) button.setAttribute("aria-current", "true");
    else button.removeAttribute("aria-current");
  }
  keyboardHeading.textContent = categories[index]?.name ?? "Components";
  renderKeyboard(splitKeyboardGroups(categories[index]));
}

function renderKeyboard(groups) {
  const keys = [];
  for (const group of groups) {
    for (const component of group) {
      // A component no installed font has cannot be recognised, so it gets no key.
      if (!component.trim() || !hasGlyph(component)) continue;
      keys.push(characterButton("key", component));
    }
  }
  keyboardElement.replaceChildren(...keys);
  keyboardElement.scrollTop = 0;
}

function setupBlocks() {
  const labels = {
    BMP:"Basic", ExA:"Ext. A", ExB:"Ext. B", ExC:"Ext. C", ExD:"Ext. D",
    ExE:"Ext. E", ExF:"Ext. F", ExG:"Ext. G", ExH:"Ext. H",
    CMP:"Compatibility", SUP:"Private use", OTH:"Other"
  };
  const container = document.getElementById("block-options");
  for (const block of blockNames) {
    const label = document.createElement("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.checked = true;
    checkbox.addEventListener("change", () => {
      if (checkbox.checked) enabledBlocks.add(block);
      else enabledBlocks.delete(block);
      search();
    });
    label.append(checkbox, document.createTextNode(labels[block]));
    container.appendChild(label);
  }
  const toggle = document.getElementById("block-toggle");
  const show = open => {
    container.classList.toggle("open", open);
    toggle.setAttribute("aria-expanded", String(open));
  };
  toggle.addEventListener("click", () => show(!container.classList.contains("open")));
  // Closes on a click elsewhere or Escape, like a menu.
  document.addEventListener("click", event => {
    if (!event.target.closest(".block-menu")) show(false);
  });
  container.addEventListener("keydown", event => {
    if (event.key === "Escape") {
      show(false);
      toggle.focus();
    }
  });
}

document.getElementById("clear").addEventListener("click", () => {
  queryInput.value = "";
  queryInput.focus();
  search();
});
document.getElementById("backspace").addEventListener("click", () => {
  queryInput.value = [...queryInput.value].slice(0, -1).join("");
  search();
});
document.getElementById("decompose").addEventListener("click", decompose);
document.getElementById("components-form").addEventListener("submit", event => {
  event.preventDefault();
  search();
});
// One listener each for the characters, the component keys, and the groups.
matchesElement.addEventListener("click", event => {
  const match = event.target.closest(".match");
  if (!match) return;
  queryInput.value = match.textContent;
  search();
});
keyboardElement.addEventListener("click", event => {
  const key = event.target.closest(".key");
  if (key) appendComponent(key.textContent);
});
categoryElement.addEventListener("click", event => {
  const button = event.target.closest(".category");
  if (button) selectCategory(Number(button.dataset.index));
});
variantInput.addEventListener("change", search);
queryInput.addEventListener("input", () => {
  clearTimeout(debounceTimer);
  debounceTimer = setTimeout(search, 120);
});
queryInput.addEventListener("keydown", event => {
  if (event.key === "Escape") {
    queryInput.value = "";
    search();
  }
});

document.querySelectorAll(".tab").forEach(tab =>
  tab.addEventListener("click", () => {
    document.querySelectorAll(".tab").forEach(t => t.classList.toggle("active", t === tab));
    document.querySelectorAll(".tab-panel").forEach(panel =>
      panel.classList.toggle("active", panel.id === `tab-${tab.dataset.tab}`)
    );
  })
);

// The character table is large: it is only unpacked when the tab is first opened.
let componentsReady = false;
let keyboardReady = false;
document.querySelector('.tab[data-tab="components"]')?.addEventListener("click", () => {
  if (!componentsReady) {
    componentsReady = true;
    setupBlocks();
  }
  if (keyboardReady) return;
  keyboardReady = true;
  // Tried again the next time the tab is opened.
  loadKeyboard().catch(error => {
    keyboardReady = false;
    summaryElement.textContent = String(error);
  });
});

(() => {
  const onTop = document.getElementById("window-on-top");
  const toTray = document.getElementById("window-to-tray");
  const errorMessage = document.getElementById("window-error");

  async function runWindowAction(button, action) {
    errorMessage.hidden = true;
    button.disabled = true;
    try {
      await action();
    } catch (error) {
      errorMessage.textContent = String(error);
      errorMessage.hidden = false;
    } finally {
      button.disabled = false;
    }
  }

  onTop.addEventListener("click", () => runWindowAction(onTop, async () => {
    const enabled = onTop.getAttribute("aria-pressed") !== "true";
    await window.__TAURI__.core.invoke("set_window_on_top", { enabled });
    onTop.setAttribute("aria-pressed", String(enabled));
  }));
  toTray.addEventListener("click", () => runWindowAction(toTray, () => {
    return window.__TAURI__.core.invoke("hide_to_tray");
  }));
})();
