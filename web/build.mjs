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

let html = await readFile(fromRoot("src/index.html"), "utf8");
html = html.replace('href="/styles.css"', 'href="./styles.css"')
  // Entry frames use srcdoc. This stops their scripts from opening other pages.
  .replace("<head>", `<head>\n    <meta http-equiv="Content-Security-Policy" content="frame-src 'none'" />`)
  .replace("</head>", '  <link rel="stylesheet" href="./web.css" />\n    <link rel="icon" href="./icon.png" />\n  </head>')
  .replace(/<nav class="tabs">[\s\S]*?<\/nav>/,
    '<header class="web-brand"><img src="./icon.png" alt="" width="28" height="28"><strong>MDict-RT</strong></header>')
  .replace('<button id="choose-files" type="button">Choose files…</button>',
    '<button id="choose-files" type="button">Choose files…</button>\n' +
    '            <input id="web-folder-input" type="file" webkitdirectory multiple hidden />\n' +
    '            <input id="web-files-input" type="file" multiple hidden />')
  .replace('    <script src="/app.js"></script>\n    <script src="/dictionary.js"></script>\n    <script src="/archive-tools.js"></script>',
    '    <script type="module" src="./backend.js"></script>');

await writeFile(dist("index.html"), html);
await writeFile(dist(".nojekyll"), "");
for (const [from, to] of [
  ["src/styles.css", "styles.css"],
  ["src/dictionary.js", "dictionary.js"],
  ["src-tauri/src/entry-frame.html", "entry-frame.html"],
  ["src-tauri/icons/icon.png", "icon.png"],
  ["web/web.css", "web.css"],
  ["web/backend.js", "backend.js"],
  ["web/worker.js", "worker.js"],
]) {
  await copyFile(fromRoot(from), dist(to));
}

