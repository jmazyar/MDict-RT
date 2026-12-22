// The sound finder of Dictionary Tools (see online_sounds.rs). It runs in a page whose policy
// blocks every connection, replaces the ways a script plays a sound with ones that only note the
// address, then runs the dictionary's scripts. The tools page sends the sound buttons (their
// start tags) in batches; each is made, its handlers are run, and the web addresses noted are
// sent back. Only the ways the viewer can play a downloaded sound are noted (entry-frame.html).
(() => {
  // Kept before the dictionary's scripts run, which may replace them.
  const host = parent;
  const post = message => host.postMessage(message, "*");
  const NativeSet = Set;
  const NativeURL = URL;
  const wait = setTimeout;

  let noted = null;
  const note = value => {
    if (!noted) return;
    try {
      const url = new NativeURL(String(value), "http://unknown.invalid/");
      if ((url.protocol === "http:" || url.protocol === "https:") && url.hostname !== "unknown.invalid") {
        noted.add(url.href);
      }
    } catch {}
  };

  // Audio and video elements, and their <source> elements.
  for (const type of [HTMLMediaElement, HTMLSourceElement]) {
    const original = Object.getOwnPropertyDescriptor(type.prototype, "src");
    Object.defineProperty(type.prototype, "src", {
      configurable: true,
      get() { return original.get.call(this); },
      set(value) { note(value); },
    });
  }
  HTMLMediaElement.prototype.play = function () { return Promise.resolve(); };
  HTMLMediaElement.prototype.load = function () {};
  const media = element => element instanceof HTMLMediaElement || element instanceof HTMLSourceElement;
  const setAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (name, value) {
    if (media(this) && String(name).toLowerCase() === "src") note(value);
    else setAttribute.call(this, name, value);
  };
  const NativeAudio = window.Audio;
  window.Audio = function Audio(src) {
    if (src !== undefined) note(src);
    return new NativeAudio();
  };
  window.Audio.prototype = NativeAudio.prototype;
  // Nothing may connect anywhere, which the page's policy already blocks.
  XMLHttpRequest.prototype.open = function () {};
  XMLHttpRequest.prototype.send = function () {};
  window.fetch = () => new Promise(() => {});
  window.open = () => null;
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "WebSocket", "EventSource", "Worker", "SharedWorker"]) {
    try { window[name] = undefined; } catch {}
  }
  try { window.navigation?.addEventListener("navigate", event => event.preventDefault()); } catch {}
  // Scripts often start a sound after a short delay: those run once the buttons are done.
  const later = [];
  window.setTimeout = (callback, delay, ...rest) => {
    if (typeof callback === "function") later.push(() => callback(...rest));
    return 0;
  };
  window.setInterval = () => 0;
  window.requestAnimationFrame = callback => window.setTimeout(callback);
  const runLater = () => {
    // A script that keeps asking again is stopped.
    for (let count = 0; later.length && count < 1000; count++) {
      try { later.shift()(); } catch {}
    }
    later.length = 0;
  };

  // The dictionary's scripts, each in its own element so one that fails does not stop the others.
  let scripts = [];
  try { scripts = JSON.parse(document.getElementById("dictionary-scripts").textContent); } catch {}
  for (const code of scripts) {
    const script = document.createElement("script");
    script.text = String(code);
    document.body.append(script);
  }
  runLater();
  // What the scripts built when they loaded, such as a shared player, stays.
  const built = new NativeSet(document.body.childNodes);

  // Sounds added as markup, such as innerHTML = '<audio src="…">'.
  const SOUND_MARKUP = "audio[src], video[src], source[src]";
  const template = document.createElement("template");

  addEventListener("message", event => {
    if (event.source !== host || !Array.isArray(event.data?.buttons)) return;
    noted = new NativeSet();
    for (const tag of event.data.buttons) {
      template.innerHTML = String(tag);
      const button = template.content.firstElementChild;
      if (!button) continue;
      // In the page, so its handlers see its attributes, parent and the page as in an entry.
      document.body.append(button);
      for (const { name } of [...button.attributes]) {
        if (!/^on[a-z]+$/i.test(name)) continue;
        try {
          const handler = button[name.toLowerCase()];
          if (typeof handler === "function") handler.call(button, new MouseEvent(name.slice(2).toLowerCase()));
        } catch {}
      }
    }
    runLater();
    // Sounds a script starts once a promise settles are noted too.
    wait(() => {
      runLater();
      for (const element of document.querySelectorAll(SOUND_MARKUP)) note(element.getAttribute("src"));
      for (const node of [...document.body.childNodes]) {
        if (!built.has(node)) node.remove();
      }
      const urls = [...noted];
      noted = null;
      post({ batch: event.data.batch, urls });
    }, 20);
  });
  post({ finderReady: true });
})();
