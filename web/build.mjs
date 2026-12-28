import { execFileSync } from "node:child_process";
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

// The site shows the same version as the app it was built with, in Settings › About.
const { version } = JSON.parse(await readFile(fromRoot("src-tauri/tauri.conf.json"), "utf8"));

// Each replacement must match, so a change to the app's page cannot silently break the site.
let html = await readFile(fromRoot("src/index.html"), "utf8");
for (const [pattern, replacement] of [
  ['<span id="app-version"></span>', `<span id="app-version">${version}</span>`],
  ['href="/styles.css"', 'href="./styles.css"'],
  ['src="/theme.js"', 'src="./theme.js"'],
  // Entry frames use srcdoc. This stops their scripts from opening other pages.
  ["<head>", `<head>\n    <meta http-equiv="Content-Security-Policy" content="frame-src 'none'" />`],
  ["</head>", '  <link rel="stylesheet" href="./web.css" />\n    <link rel="icon" href="./icon.png" />\n  </head>'],
  [/<nav class="tabs">[\s\S]*?<\/nav>/,
    '<header class="web-brand"><img src="./icon.png" alt="" width="28" height="28"><strong>MDict-RT</strong></header>'],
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
  ["web/web.css", "web.css"],
  ["web/backend.js", "backend.js"],
  ["web/worker.js", "worker.js"],
  // Ignore Traditional or Simplified Chinese (Settings › Searching), with OpenCC's license.
  ["src-tauri/resources/traditional-simplified.txt", "traditional-simplified.txt"],
  ["src-tauri/resources/OpenCC-LICENSE.txt", "OpenCC-LICENSE.txt"],
]) {
  await copyFile(fromRoot(from), dist(to));
}

