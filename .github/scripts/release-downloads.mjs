import { readFileSync } from "node:fs";

const [notesPath, assetsPath, releaseTag] = process.argv.slice(2);
if (!releaseTag) throw new Error("Provide the release tag for the download links.");
const notes = readFileSync(notesPath, "utf8");
const assets = JSON.parse(readFileSync(assetsPath, "utf8"));

const start = "<!-- mdict-downloads:start -->";
const end = "<!-- mdict-downloads:end -->";
const platforms = [
  { name: "Windows", icon: "🪟", note: "Installers and the portable app need the Microsoft Edge WebView2 Runtime, which most Windows 10 and 11 PCs already have. Run the portable app from a folder you can write to." },
  { name: "Linux", icon: "🐧", note: "The AppImage bundles its libraries. The portable archive is smaller but needs GTK 3, WebKitGTK 4.1, and Ayatana AppIndicator; extract it and run `./mdict-rt`." },
  { name: "macOS", icon: "🍎", note: "Open the DMG and copy the app out before running it. The app is ad-hoc signed and not notarized, so Control-click it and choose **Open** the first time." },
  { name: "Android", icon: "🤖", note: "Most phones and tablets need the ARM64 APK. The x86-64 APK is for emulators and x86 devices." },
  { name: "iOS", icon: "📱", note: "The iPhone app is unsigned: install it with a sideloading tool such as [AltStore](https://altstore.io/), [SideStore](https://sidestore.io/), or [Sideloadly](https://sideloadly.io/), which signs it with your Apple ID. With a free Apple ID the app must be refreshed every 7 days, which AltStore and SideStore do for you. The Simulator ZIP is for Apple Silicon Macs: extract it and drag the app into Simulator." },
  { name: "Other", icon: "📦", note: "" },
];
const archOrder = ["iPhone and iPad", "x64", "Apple Silicon", "Intel", "Universal", "ARM64", "x86-64", "—"];

// Returns [platform, architecture, type, rank]; a lower rank is listed first.
function describe(name) {
  const filename = name.toLowerCase();
  const arm = /arm64|aarch64/.test(filename);
  const desktopArch = arm ? "ARM64" : "x64";
  if (filename.endsWith(".exe") && filename.includes("setup")) return ["Windows", desktopArch, "Installer (recommended)", 0];
  if (filename.endsWith(".msi")) return ["Windows", desktopArch, "MSI installer", 1];
  if (filename.includes("portable-win") && filename.endsWith(".zip")) return ["Windows", desktopArch, "Portable ZIP", 2];
  if (filename.endsWith(".exe")) return ["Windows", desktopArch, "Standalone executable", 3];
  if (filename.endsWith(".appimage")) return ["Linux", desktopArch, "AppImage (recommended)", 0];
  if (filename.includes("portable-linux") && filename.endsWith(".tar.gz")) return ["Linux", desktopArch, "Portable archive", 1];
  if (filename.endsWith(".dmg")) {
    const architecture = arm ? "Apple Silicon" : /x64|x86_64|amd64/.test(filename) ? "Intel" : "Universal";
    return ["macOS", architecture, "Disk image", 0];
  }
  if (filename.endsWith(".apk")) {
    if (arm) return ["Android", "ARM64", "APK (most devices)", 0];
    if (/x64|x86_64/.test(filename)) return ["Android", "x86-64", "APK", 1];
    return ["Android", "—", "APK", 2];
  }
  if (filename.endsWith(".ipa")) return ["iOS", "iPhone and iPad", "Unsigned app (sideload)", 0];
  if (filename.includes("ios-simulator") && filename.endsWith(".zip")) return ["iOS", "Apple Silicon", "Simulator app", 1];
  return ["Other", "—", "Additional file", 0];
}

function size(bytes) {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return bytes >= 1024 ? `${Math.round(bytes / 1024)} KB` : `${bytes} B`;
}

function link({ name, browser_download_url }) {
  // Draft assets can have temporary "untagged-…" URLs until publication.
  const url = new URL(browser_download_url);
  url.pathname = url.pathname.replace(/\/releases\/download\/[^/]+\//,
    `/releases/download/${encodeURIComponent(releaseTag)}/`);
  const label = name.replace(/[\\[\]|`]/g, "\\$&");
  return `[${label}](<${url}>)`;
}

const downloads = assets.map(asset => {
  const [platform, arch, type, rank] = describe(asset.name);
  return { ...asset, platform, arch, type, rank };
});
if (!downloads.length) throw new Error("No release assets were uploaded.");

const sections = platforms.flatMap(({ name, icon, note }) => {
  const files = downloads.filter(d => d.platform === name).sort((a, b) =>
    archOrder.indexOf(a.arch) - archOrder.indexOf(b.arch) || a.rank - b.rank || a.name.localeCompare(b.name));
  if (!files.length) return [];
  return [
    `#### ${icon} ${name}`,
    "",
    "| Architecture | Type | File | Size |",
    "| --- | --- | --- | ---: |",
    ...files.map(d => `| ${d.arch} | ${d.type} | ${link(d)} | ${size(d.size)} |`),
    "",
    ...(note ? [note, ""] : []),
  ];
});

// The web version has no file: it is opened, or installed as an app, from its site.
const web = [
  "#### 🌐 Web",
  "",
  "[Open in your browser](https://jmazyar.github.io/MDict-RT/) · [Install as an app](https://jmazyar.github.io/MDict-RT/web/?install)",
  "",
];

const table = [
  start,
  "",
  "### Downloads",
  "",
  ...sections,
  ...web,
  end,
].join("\n");

const sectionStart = notes.indexOf(start);
const sectionEnd = notes.indexOf(end, sectionStart + start.length);
const body = sectionStart >= 0 && sectionEnd >= 0
  ? notes.slice(0, sectionStart) + table + notes.slice(sectionEnd + end.length)
  : [notes.trimEnd(), table].filter(Boolean).join("\n\n");

console.log(body.trimEnd());
