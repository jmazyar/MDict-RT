// The sound finder of Dictionary Tools (see online_sounds.rs). It runs before the dictionary's
// scripts, in a page whose policy blocks every connection, and replaces the ways a script
// plays or fetches a sound with ones that only note the address. The tools page then sends
// the code of the dictionary's sound buttons in batches; each is run on a stand-in button,
// and the web addresses noted are sent back.
(() => {
  let noted = null;
  const note = value => {
    if (!noted) return;
    try {
      const url = new URL(String(value), "http://unknown.invalid/");
      if ((url.protocol === "http:" || url.protocol === "https:") && url.hostname !== "unknown.invalid") {
        noted.add(url.href);
      }
    } catch {}
  };

  // Audio and video elements, and their <source> elements.
  for (const type of [HTMLMediaElement, HTMLSourceElement, HTMLEmbedElement]) {
    const original = Object.getOwnPropertyDescriptor(type.prototype, "src");
    Object.defineProperty(type.prototype, "src", {
      configurable: true,
      get() { return original.get.call(this); },
      set(value) { note(value); },
    });
  }
  HTMLMediaElement.prototype.play = function () { return Promise.resolve(); };
  HTMLMediaElement.prototype.load = function () {};
  const playable = element => element instanceof HTMLMediaElement || element instanceof HTMLSourceElement ||
    element instanceof HTMLEmbedElement || element instanceof HTMLObjectElement;
  const setAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (name, value) {
    if (playable(this) && /^(src|data)$/i.test(name)) note(value);
    else setAttribute.call(this, name, value);
  };
  const NativeAudio = window.Audio;
  window.Audio = function (src) {
    if (src !== undefined) note(src);
    return new NativeAudio();
  };
  XMLHttpRequest.prototype.open = function (method, url) { note(url); };
  XMLHttpRequest.prototype.send = function () {};
  window.fetch = request => {
    note(request instanceof Request ? request.url : request);
    return new Promise(() => {});
  };
  window.open = url => {
    note(url);
    return null;
  };
  // Scripts often start a sound after a short delay: run it at once.
  window.setTimeout = (callback, delay, ...rest) => {
    if (typeof callback === "function") {
      try { callback(...rest); } catch {}
    }
    return 0;
  };
  window.setInterval = () => 0;

  // Sounds added as markup, such as innerHTML = '<embed src="…">'.
  const SOUND_MARKUP = "audio[src], video[src], source[src], embed[src], object[data], bgsound[src]";

  addEventListener("message", event => {
    if (event.source !== parent || !Array.isArray(event.data?.buttons)) return;
    const urls = new Set();
    for (const code of event.data.buttons) {
      noted = new Set();
      const button = document.createElement("img");
      document.body.append(button);
      try {
        new Function("event", String(code)).call(button, new MouseEvent("click"));
      } catch {}
      for (const element of document.querySelectorAll(SOUND_MARKUP)) {
        note(element.getAttribute("src") ?? element.getAttribute("data"));
      }
      document.body.replaceChildren();
      for (const url of noted) urls.add(url);
    }
    noted = null;
    parent.postMessage({ batch: event.data.batch, urls: [...urls] }, "*");
  });
})();
