import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const fromRoot = path => new URL(`../${path}`, import.meta.url);
// The assembled site goes straight into docs/web, which GitHub Pages publishes.
const dist = path => fromRoot(`docs/web/${path}`);
const wasm = fromRoot("web/reader/target/wasm32-unknown-unknown/release/mdict_web_reader.wasm");

await mkdir(dist("wasm/"), { recursive: true });
execFileSync("wasm-bindgen", [
  "--target", "web",
  "--no-typescript",
  "--out-dir", fileURLToPath(dist("wasm/")),
  fileURLToPath(wasm),
], { stdio: "inherit" });

// Binaryen's wasm-opt makes the reader about a tenth smaller. The workflow always has it; a
// local build without it still works, only larger. The features are the ones Rust's
// WebAssembly target uses, which current browsers all support.
const reader = fileURLToPath(dist("wasm/mdict_web_reader_bg.wasm"));
try {
  execFileSync("wasm-opt", [
    "-Oz",
    "--enable-bulk-memory", "--enable-nontrapping-float-to-int", "--enable-sign-ext",
    "--enable-mutable-globals", "--enable-multivalue", "--enable-reference-types",
    reader, "-o", reader,
  ], { stdio: "inherit" });
} catch (error) {
  if (error.code !== "ENOENT") throw error;
  console.warn("build.mjs: wasm-opt not found; the WebAssembly reader is left unoptimised.");
}

// The version names the offline cache (sw.js). Settings › About shows the build date instead:
// MDICT_BUILD_DATE from the release workflow, as in the apps, or else today.
const { version } = JSON.parse(await readFile(fromRoot("src-tauri/tauri.conf.json"), "utf8"));
const buildDate = /^\d{4}-\d{2}-\d{2}$/.test(process.env.MDICT_BUILD_DATE || "")
  ? process.env.MDICT_BUILD_DATE : new Date().toISOString().slice(0, 10);

// Each replacement must match, so a change to the app's page cannot silently break the site.
let html = await readFile(fromRoot("src/index.html"), "utf8");
for (const [pattern, replacement] of [
  ['<small id="build-date"></small>', `<small id="build-date" data-date="${buildDate}"></small>`],
  ['href="/styles.css"', 'href="./styles.css"'],
  ['src="/theme.js"', 'src="./theme.js"'],
  // Entry frames use srcdoc. This stops their scripts from opening other pages.
  ["<head>", `<head>\n    <meta http-equiv="Content-Security-Policy" content="frame-src 'none'" />`],
  // Installable as an app (PWA): the manifest, icons and colour of the app's window.
  ["</head>", '  <link rel="stylesheet" href="./web.css" />\n    <link rel="icon" href="./icon.png" />\n' +
    '    <link rel="manifest" href="./manifest.webmanifest" />\n    <link rel="apple-touch-icon" href="./icon-512.png" />\n' +
    '    <meta name="theme-color" content="#0f766e" />\n    <meta name="mobile-web-app-capable" content="yes" />\n  </head>'],
  [/<nav class="tabs">[\s\S]*?<\/nav>/,
    '<header class="web-brand"><img src="./icon.png" alt="" width="28" height="28"><strong>MDict-RT</strong>' +
    '<button id="web-install" type="button">Install app</button></header>'],
  // How to install the site as an app; backend.js opens it.
  ['<dialog id="copy-dialog"', `<dialog id="install-dialog" class="settings-dialog install-dialog" aria-labelledby="install-heading">
      <form method="dialog">
        <h2 id="install-heading">Install MDict-RT</h2>
        <p>Installed, MDict-RT has its own icon and window and works offline. It never keeps your dictionaries: choose them each time you open it.</p>
        <p>If your browser does not show an Install button:</p>
        <ul>
          <li><strong>Android (Chrome):</strong> menu ⋮ › <strong>Install app</strong> or <strong>Add to Home screen</strong>.</li>
          <li><strong>iPhone and iPad (Safari):</strong> <strong>Share</strong> › <strong>Add to Home Screen</strong>.</li>
          <li><strong>Mac (Safari):</strong> <strong>File</strong> › <strong>Add to Dock</strong>.</li>
          <li><strong>Windows, macOS, Linux (Chrome or Edge):</strong> the install icon in the address bar.</li>
          <li>Firefox on a computer cannot install apps.</li>
        </ul>
        <div class="settings-footer">
          <button value="close">Close</button>
          <button id="install-now" type="button" class="primary" hidden>Install</button>
        </div>
      </form>
    </dialog>
    <dialog id="copy-dialog"`],
  ['<button id="choose-files" type="button">Choose files…</button>',
    '<button id="choose-files" type="button">Choose files…</button>\n' +
    '            <input id="web-folder-input" type="file" webkitdirectory multiple hidden />\n' +
    '            <input id="web-files-input" type="file" multiple hidden />'],
  // The Character Components and Dictionary Tools tabs are only in the desktop app.
  [/\n      <section id="tab-components"[\s\S]*?\n(?=    <\/main>)/, "\n"],
  ['    <script src="/app.js"></script>\n    <script src="/dictionary.js"></script>\n    <script src="/archive-tools.js"></script>',
    // backend.js loads dictionary.js, which the browser can fetch at the same time.
    '    <link rel="modulepreload" href="./dictionary.js" />\n    <script type="module" src="./backend.js"></script>'],
]) {
  const replaced = html.replace(pattern, replacement);
  if (replaced === html) throw new Error(`build.mjs: the app page no longer contains ${pattern}`);
  html = replaced;
}

await writeFile(dist("index.html"), html);
await writeFile(dist(".nojekyll"), "");
for (const [from, to] of [
  ["src/styles.css", "styles.css"],
  ["src/dictionary.js", "dictionary.js"],
  ["src/theme.js", "theme.js"],
  ["src-tauri/src/entry-frame.html", "entry-frame.html"],
  // The 256 px icon is plenty for a favicon and the 28 px header, at a quarter of the size.
  ["src-tauri/icons/icon-256.png", "icon.png"],
  // The larger icon, for installing as an app.
  ["src-tauri/icons/icon.png", "icon-512.png"],
  ["web/web.css", "web.css"],
  ["web/backend.js", "backend.js"],
  ["web/worker.js", "worker.js"],
  // Ignore Traditional or Simplified Chinese (Settings › Searching), with OpenCC's license.
  ["src-tauri/resources/traditional-simplified.txt", "traditional-simplified.txt"],
  ["src-tauri/resources/OpenCC-LICENSE.txt", "OpenCC-LICENSE.txt"],
]) {
  await copyFile(fromRoot(from), dist(to));
}

// Installing as an app (PWA). The manifest names the app and its icons; the service worker
// keeps the site's own files, so the installed app opens and works offline. Dictionaries are
// never stored: they are chosen again each time, as on the web page.
await writeFile(dist("manifest.webmanifest"), JSON.stringify({
  name: "MDict-RT",
  short_name: "MDict-RT",
  description: "An offline dictionary for MDict files (.mdx and .mdd).",
  id: "./",
  start_url: "./",
  scope: "./",
  display: "standalone",
  background_color: "#ecf3f3",
  theme_color: "#0f766e",
  icons: [
    { src: "icon.png", sizes: "256x256", type: "image/png" },
    { src: "icon-512.png", sizes: "512x512", type: "image/png", purpose: "any" },
  ],
}, null, 2));

// Every file of the site, kept when the app is installed. Their hash names the cache, so a new
// release replaces the old files the next time the app is opened online.
const files = [
  "./", "index.html", "styles.css", "dictionary.js", "theme.js", "entry-frame.html", "icon.png", "icon-512.png",
  "web.css", "backend.js", "worker.js", "manifest.webmanifest", "traditional-simplified.txt", "OpenCC-LICENSE.txt",
  "wasm/mdict_web_reader.js", "wasm/mdict_web_reader_bg.wasm",
];
const hash = createHash("sha256");
for (const file of files.slice(1)) hash.update(await readFile(dist(file)));
const cache = `mdict-rt-${version}-${hash.digest("hex").slice(0, 12)}`;
await writeFile(dist("sw.js"), `// Made by web/build.mjs. Keeps the site's own files for the installed app (PWA), so it works
// offline. It never touches dictionaries, which the page reads from the files chosen.
const CACHE = ${JSON.stringify(cache)};
const FILES = ${JSON.stringify(files)};

self.addEventListener("install", event => {
  // Straight from the server, not from the browser's own (possibly older) copies.
  event.waitUntil(caches.open(CACHE)
    .then(cache => cache.addAll(FILES.map(file => new Request(file, { cache: "reload" }))))
    .then(() => self.skipWaiting()));
});

self.addEventListener("activate", event => {
  event.waitUntil(caches.keys()
    .then(names => Promise.all(names.filter(name => name.startsWith("mdict-rt-") && name !== CACHE).map(name => caches.delete(name))))
    .then(() => self.clients.claim()));
});

// The site's files, the page included, come from the cache, so the page and its scripts are
// always of one release; else from the network. A new release is fetched in the background
// (a changed sw.js); backend.js reloads into it while no dictionaries are chosen, or else it is
// used the next time the app opens. Anything else is left alone.
self.addEventListener("fetch", event => {
  const request = event.request;
  if (request.method !== "GET" || new URL(request.url).origin !== self.location.origin) return;
  const cached = request.mode === "navigate" ? caches.match("./") : caches.match(request, { ignoreSearch: true });
  event.respondWith(cached.then(found => found ?? fetch(request)));
});
`);
