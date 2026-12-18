# <img src="src-tauri/icons/icon.png" width="36" height="36" alt="" align="top"> MDict-RT

MDict-RT is an offline dictionary for MDict files, created by Javad Mazyar and built with [Rust](https://www.rust-lang.org/) and [Tauri v2](https://v2.tauri.app/).

[![Latest release](https://img.shields.io/github/v/release/jmazyar/MDict-RT?label=latest%20release&logo=github&sort=semver)](https://github.com/jmazyar/MDict-RT/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/jmazyar/MDict-RT/total?logo=github)](https://github.com/jmazyar/MDict-RT/releases)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-CE422B?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Built with Tauri v2](https://img.shields.io/badge/built%20with-Tauri%20v2-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Web version built with WebAssembly](https://img.shields.io/badge/web%20built%20with-WebAssembly-654FF0?logo=webassembly&logoColor=white)](https://webassembly.org/)

<p align="center">
  <a href="#download"><img alt="Download" src="https://img.shields.io/badge/Download-2563EB?style=for-the-badge&logo=github&logoColor=white"></a>
  <a href="https://jmazyar.github.io/MDict-RT/"><img alt="Open in your browser" src="https://img.shields.io/badge/Open%20in%20your%20browser-654FF0?style=for-the-badge&logo=webassembly&logoColor=white"></a>
</p>

<p align="center">
  <img src="docs/screenshots/desktop.png" height="360" alt="MDict-RT on the desktop, showing a word from three dictionaries">
  <img src="docs/screenshots/phone.png" height="360" alt="A definition on a phone">
</p>

<details>
<summary>More screenshots</summary>

<p align="center">
  <img src="docs/screenshots/desktop-dark.png" width="720" alt="The dark theme on the desktop">
</p>
<p align="center">
  <img src="docs/screenshots/settings.png" width="720" alt="Settings">
</p>
<p align="center">
  <img src="docs/screenshots/phone-groups.png" width="200" alt="The word index groups on a phone">
  <img src="docs/screenshots/phone-index-dark.png" width="200" alt="The word index on a phone in the dark theme">
</p>

</details>

## Contents

- [Download](#download)
- [Using the dictionary](#using-the-dictionary)
- [Web version](#web-version)
- [Dictionary tools](#dictionary-tools)
- [Build with Docker Compose](#build-with-docker-compose)
- [GitHub releases](#github-releases)
- [Android and iOS](#android-and-ios)
- [Testing and maintenance](#testing-and-maintenance)

## Download

| Platform | Installer or app | Portable, no installation |
| --- | --- | --- |
| **Windows** | [x64 or ARM64 installer](https://github.com/jmazyar/MDict-RT/releases/latest) | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-win64.zip) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-windows-arm64.zip) |
| **Linux** | [x64 or ARM64 AppImage](https://github.com/jmazyar/MDict-RT/releases/latest) | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-linux-x64.tar.gz) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-linux-arm64.tar.gz) |
| **macOS** | [Apple Silicon or Intel DMG](https://github.com/jmazyar/MDict-RT/releases/latest) | |
| **Android** | [Most phones (ARM64)](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-Android-arm64.apk) · [x86-64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-Android-x86_64.apk) | |
| **iOS** | [Simulator build only](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-iOS-simulator.zip) | |
| **Web** | [Open in your browser](https://jmazyar.github.io/MDict-RT/) | [Static site ZIP](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-web.zip) |

Direct links always download the newest version. For installers, AppImages, and DMGs, pick the file for your computer on the latest release page.

### Installation notes

On Windows, use an installer for a standard installation, or extract the portable ZIP and run `MDict-RT.exe` directly. The computer must have the Microsoft Edge WebView2 Runtime, which is already present on most current Windows systems.
Windows packages list Javad Mazyar as publisher. The macOS and iOS app bundles include the creator credit in their metadata.

The portable ZIP is also available as a downloadable artifact on the workflow run for 30 days. On Linux, use the smaller executable archive if your system already has GTK 3, WebKitGTK 4.1, and the Ayatana AppIndicator runtime. Extract it and run `./mdict-rt`. The AppImage includes additional libraries and keeps settings beside the downloaded file. On macOS, copy the app out of the mounted DMG before opening it.

Run the app from a folder you can write to. It creates `mdict-data` beside the executable and stores the selected dictionary folder and dictionary order in `mdict-data/settings.json`. On Windows and Linux, the embedded browser stores its cache under `mdict-data/webview`. On macOS, the embedded browser uses an in-memory profile.

If you have an `M Dict` folder next to the executable, the app opens it the first time you run it. Dictionary files are read in place.

## Using the dictionary

1. Start MDict-RT and click **Choose folder…**, or **Choose files…** to open individual dictionaries.
2. Select the folder that holds your MDict dictionaries. Every `.mdx` file in the folder and its sub-folders is loaded. Matching resource files (`name.mdd`, `name.1.mdd`, …) and files next to the `.mdx` (for example its `.css`) supply images, sounds, and styles. With **Choose files…**, pick only the `.mdx` files. The app finds their matching files in the same folder.
3. Type a word. The word list on the left shows the headwords that start with what you type; press Enter or the blue search button, click a word, or use the arrow keys to see its definitions from every dictionary that contains it. A word chosen from the list goes into the search box, selected, so you can type the next word straight away. Typing always wins: a word you were moving to with the arrow keys is not looked up once you type. Clicking into the search box edits it as usual. The ← and → buttons at the left of the search box go back and forward through the words you looked up.

Your choice is remembered and reopened on the next start. Once dictionaries are loaded, **Choose folder…** and **Choose files…** move to **Settings**, which also shows what is open. After adding or removing dictionary files, restart the app or choose the folder again.

- Links between entries (`entry://`) open the linked word; use ← / → (or Alt+Left / Alt+Right) to go back and forward.
- Sound links (`sound://`) and audio players in entries play audio stored in the `.mdd` files (MP3, WAV, OGG, M4A). Speex pronunciations (`.spx`), common in older dictionaries, are converted to WAV on the fly, because web views cannot play Speex.
- If a word has no entry, **Did you mean** lists words with a similar spelling from the loaded dictionaries.
- Click a dictionary's title bar to collapse or expand its section.
- Select a dictionary in the right-hand **Dictionaries** list to jump to its definition for the current word.
- Click **About dictionaries** after a folder loads to browse the About pages for all loaded dictionaries. The list on the right jumps to each page.
- Each lookup opens the first matching dictionary. Opening another closes the previous one. **Expand all** lets sections stay open together, and **Collapse all** closes them and returns to single-section mode.
- Use **Settings → Dictionaries → Order** to move dictionaries up or down or sort by title, filename, folder path, or entry count. The default is folder and filename. The app remembers custom orders for each library folder and uses them for lookups and About pages.
- Open **Settings** to switch between Light and Dark themes, adjust the reading text size, or choose whether definition headers show each dictionary's filename (the default) or its title. Turn on **Tapping/Clicking a word in an entry looks it up** to look up a word with one tap or click. Links, buttons, and other controls in entries still work as before.
- Right-click a single selected word for **Look up**, **Copy**, or **Select all**. A selection containing spaces opens the system or browser menu. Hold **Shift** while right-clicking to open that menu for any selection.
- Use **Always on top** to keep the window above other windows. **Hide to tray** hides the window. Click the tray icon to bring it back. The tray menu also has **Show MDict-RT** and **Quit**.
- Entries can use inline scripts and styles, plus local dictionary resources, for controls such as expandable sections.

MDict-RT reads MDX dictionaries and MDD resource archives in MDict 1.x, 2.x, and 3.0 formats. The reader supports zlib, LZO, uncompressed blocks, and built-in index and block encryption. Dictionaries that require a registration code remain unsupported. A damaged file is reported instead of being read: single blocks and records are limited to 256 MB on the desktop and 64 MB on phones and in the web version, and a file's headwords to four times that. Dictionary Tools creates archives in MDict 2.0 format.

The **Character Components** tab contains the built-in Chinese character component search: pick components from the on-screen keyboard, or type them, to find characters that contain them.

### Word index

- **Word groups:** with an empty search box, the index shows groups instead of a list: **#** for words that start with a digit or symbol, then one group for each letter, with the number of words in each. Choose a group to see the groups under it (A, then Ab, then Abs, …). A group with 50 words or fewer lists its words. This works the same with **All dictionaries** as with one. An index with more than 400 first letters, as in Chinese, stays a plain list.
- **Path:** the path above the index, such as **All › A › Ab**, shows the groups you chose; choose a step to go back up. While a word is open, the path shows the groups that word is in; while you type, it is hidden. Choose a step to see that group without closing the word. Typing or following a link goes back to the list.
- **Word list:** the list shows 50 words of the whole index at a time. **▲** above it shows the 50 words before them and **▼** below it the 50 after, like turning pages; so do the Up and Down keys past either end.
- **Words from:** when more than one dictionary is loaded, this menu above the index limits the groups and the list to one dictionary, to go through its entries one by one. That dictionary's definition is then shown first.

## Web version

The web app uses WebAssembly to read MDict 1.x, 2.x, and 3.0 dictionaries in a browser. Choose a folder, or select the `.mdx` files with their matching `.mdd` files and sidecar resources. A web page can only read the files you select, so it cannot find `.mdd` files for you. If you leave them out, use **Add .mdd files…** or **Choose files…** to add them to the open dictionaries. The browser reads them locally, including images, pronunciation audio, and CSS. Dictionary scripts, such as expandable sections, run in an isolated frame without network access. The desktop-only tools are unavailable in the web version. Select your files again after refreshing the page.

### Publish to GitHub Pages

Set **Settings → Pages → Build and deployment → Source** to **GitHub Actions**. This works on the free plan for this public repository.

The release workflow deploys the site after publishing a release with **Web** selected, when the run uses the default branch or an allowed tag. **Build only** provides a downloadable Web build. Ordinary branch commits leave the site as published.

If GitHub rejects a tag deployment, open **Settings → Environments → github-pages → Deployment branches and tags**. Choose **Selected branches and tags**, add a **Branch** rule for the default branch and a **Tag** rule for `v*`, then rerun the failed deployment job.

The Web build writes the site to `docs/web`. Pages publishes the generated files directly from the workflow artifact.

To build and preview locally, install Node.js, Rust, and `wasm-bindgen-cli` 0.2.130, then run:

```bash
rustup target add wasm32-unknown-unknown
cargo build --locked --release --target wasm32-unknown-unknown --manifest-path web/reader/Cargo.toml
node web/build.mjs
python3 -m http.server 8080 --directory docs
```

Open `http://localhost:8080`.

`web/build.mjs` adapts the app page for the web. If a change to `src/index.html` means one of its edits no longer applies, the build stops with an error instead of producing a broken site.

## Dictionary tools

Open **Dictionary Tools** to create or extract MDX and MDD archives.

- **Extract to a project** opens the result in the editor. Each project contains `project.json`, `title.txt`, `about.html`, and a matching icon when available. Icons can come from a sidecar image, a local About image, or bundled MDD resources. MDX projects contain `entries.txt`. MDD projects keep their files and subfolders under `resources/`.
- Edit the entry and resource files in the project folder. Change the title, About HTML, sidecar icon, and archive options in the editor, then choose **Build archive**. Use **Open project…** to reopen the extracted folder or load settings edited in `project.json`.
- To start from scratch, choose MDX with a UTF-8 text source, or choose MDD with a resource folder. Each MDX source entry starts with a headword on its own line, followed by its definition and a separate `</>` line.
- Extract numbered companion MDD files separately and rebuild with their original names. For example, `Example.mdx`, `Example.mdd`, and `Example.1.mdd` belong in the same output folder.

**Advanced settings** includes separate key and record compression, block sizes, MDX output encoding, index encryption, key flags, and additional header attributes. Projects retain supported settings and show a note when a legacy format, LZO, or an unknown block target or compression level requires a replacement. Builds use MDict 2.0. MDD resource files must be between 1 byte and 256 MiB. Choose a new output filename or extraction directory, since the tool does not overwrite existing outputs.

```text
apple
<p>A fruit.</p>
</>
pear
<p>Another fruit.</p>
</>
```

## Build with Docker Compose

Docker and the Compose plugin are the only host build requirements. The container installs Rust, Tauri CLI 2.13.0, and the Linux libraries needed to build; none of those build dependencies need to be installed on the host.

The Docker files and browser tests are in the `dev` folder. Run the build from the repository root:

```bash
LOCAL_UID="$(id -u)" LOCAL_GID="$(id -g)" docker compose -f dev/compose.yaml run --build --rm tauri
```

Linux bundles are written to `src-tauri/target/release/bundle/`. They are built for Linux; this setup does not cross-compile Windows installers.

## GitHub releases

Get installers and portable packages from the [latest release](https://github.com/jmazyar/MDict-RT/releases/latest). Each published release lists its downloads grouped by platform, with the architecture, package type, and file size of each file, and the recommended file first. [Browse all releases](https://github.com/jmazyar/MDict-RT/releases).

### Run a build or release manually

Releases are started by hand only; pushing a tag does not start a build. Open **Actions → Build/Release → Run workflow**. Choose a branch or tag to build, enter a tag or leave it empty, pick a mode, then tick what to run: **Run the tests**, **Update README screenshots**, and the platforms. Everything is ticked by default. To only run the tests or update the screenshots, choose **Build only** and untick every platform. [Open the release workflow](https://github.com/jmazyar/MDict-RT/actions/workflows/release.yml).

| Mode | Tag | Where to find the packages |
| --- | --- | --- |
| **Publish release** (default) | Optional: empty publishes the next patch version, starting at `v0.0.1` | A published release under **GitHub Releases** once the selected builds and uploads succeed |
| **Build only** | Optional | **Artifacts** on the workflow run |

With a blank tag, **Build only** uses the native app version from `src-tauri/tauri.conf.json` on the selected ref. With a blank tag, **Publish release** takes the newest published release and adds one to its last number, so `v0.0.1` is followed by `v0.0.2`. A tag such as `v0.2` sets the native package version to `0.2.0`. For releases, a new tag points to the commit being built, and an existing tag must already point to that commit. Published releases are protected from replacement. Avoid pushing changes to `.github/workflows` while a release is building: GitHub then refuses to let the run create the new tag. The run says so, and you can either start it again from the latest commit or push the tag yourself and re-run the failed jobs.

| Option | What it does |
| --- | --- |
| **Run the tests** | The **Tests** job: Rust unit tests, a web build from the current code, and the browser tests in Chromium, Firefox, and WebKit. Always on for **Publish release**, which creates the release only when the tests and all selected builds pass. |
| **Update README screenshots** | Also runs the tests, takes the screenshots with sample dictionaries (`dev/tests/screenshots.py`), and commits them to `docs/screenshots` in your name, only when every test passes. With **Publish release**, the README pictures then show the version being published. |

The screenshots are also kept with every run that tests, as the **screenshots** artifact. Rust and Gradle build caches make repeated runs faster.

### Add release notes with an annotated tag

The workflow creates the tag on the commit it builds. To put your own notes above the download guide, create and push an annotated tag first, then run the workflow from that tag (or from the commit it points to) and enter the same tag. Both short tags such as `v0.2` and full tags such as `v0.2.0` are supported. GitHub also generates a changelog.

```bash
git tag -a v0.2.0 -m "Summarize the changes in this release"
git push origin refs/tags/v0.2.0
```

To remove a tag, delete it locally and, if you pushed it, delete the remote tag. Manage any corresponding GitHub release separately from its release page.

```bash
git tag -d v0.2.0
git push origin --delete refs/tags/v0.2.0
```

## Android and iOS

The mobile app opens directly to Dictionary. Tap **Choose folder…** and select the folder containing your dictionaries in the system picker. The app copies the folder into private storage, preserving its subfolders, MDX and MDD files, and sidecar assets such as CSS and JavaScript. Your original folder is left in place. Lookups work offline after the copy. To pick up edits to the source folder, select it again. Imports from older versions remain available until you select a different library. Once dictionaries are loaded, **Choose folder…** is in **Settings**. On Android, select text in any app and choose **MDict-RT** from the text selection menu, or share text to **MDict-RT**. On iOS, share text to **MDict-RT** from the Share menu. Inside MDict-RT, long-press a word: on Android the menu starts with **Look up**, **Copy**, and **Select all**, followed by the usual items such as **Share**; on iOS 16 and later it starts with **Look up**. When more than one word is selected, the menu is the usual system menu, without MDict-RT's own item. Tapping the search box opens the word index. Tap **Word index** or **Definitions** to switch views and use **Jump to dictionary** to switch sources.

Scrolling down a definition hides the search area, and it stays hidden while you read. Tap **Search** or **Word index** to show it again. On Android, the back gesture closes Settings or About, goes from a definition to the word search with the keyboard open and the word selected, so you can type a new one straight away, and then leaves the app. It does not step back through the word groups. On iOS, swipe from the left edge of the screen for the same steps, except leaving the app.

Desktop builds use the identifier `com.dictr.mdict-rust`. Android and iOS use `com.dictr.mdictrust` and omit Character Components and Dictionary Tools. The rebrand keeps the existing bundle identifiers and private dictionary storage.

For a manual mobile build, select **Android** or **iOS Simulator** and **Build only** in **Build/Release**. Download **MDict-RT-Android-arm64** for most Android phones or **MDict-RT-Android-x86_64** for an x86-64 device or emulator. For a manual build, extract the downloaded artifact ZIP and install the APK inside. GitHub releases attach the APKs directly.

The workflow signs APKs with a temporary key by default. To support updates over existing installs, set the repository Actions secrets `ANDROID_KEYSTORE_BASE64` (a base64-encoded PKCS#12 keystore with the alias `mdict`) and `ANDROID_KEYSTORE_PASSWORD`, then reuse that key for subsequent builds.

To build locally, install the platform tools in the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and Tauri CLI 2.13.

```bash
# Android with JDK, SDK, and NDK installed
cargo tauri android init
cargo tauri icon src-tauri/icons/icon.png
android_res=src-tauri/gen/android/app/src/main/res
for icon in ic_launcher ic_launcher_round; do
  cp src-tauri/icons/android-launcher.xml "$android_res/mipmap-anydpi-v26/$icon.xml"
done
cargo tauri android build --debug --apk --target aarch64 x86_64

# iOS simulator on macOS with Xcode
cargo tauri ios init
cargo tauri icon src-tauri/icons/icon.png
cargo tauri ios build --no-sign --target aarch64-sim
```

A physical iPhone build or App Store upload requires an Apple development team and signing. Google Play uploads require a signed Android release bundle.

## Testing and maintenance

To run the unit tests in the build container:

```bash
LOCAL_UID="$(id -u)" LOCAL_GID="$(id -g)" docker compose -f dev/compose.yaml run --build --rm tauri cargo test --manifest-path src-tauri/Cargo.toml
```

To test the app page and the web version in Chromium, Firefox, and WebKit:

```bash
docker compose -f dev/compose.yaml run --rm browser-tests
```

The browser tests are in `dev/tests`. `test_app.py` checks the app page with a stand-in for the Tauri backend, and `test_web.py` checks the web version in `docs/web` with small generated dictionaries.

To run every check on GitHub instead, open **Actions → Build/Release → Run workflow**, choose **Build only**, and untick the platforms; see [Run a build or release manually](#run-a-build-or-release-manually).

To open a shell in the build container:

```bash
LOCAL_UID="$(id -u)" LOCAL_GID="$(id -g)" docker compose -f dev/compose.yaml run --build --rm --entrypoint bash tauri
```

To remove the image and cached Cargo dependencies:

```bash
docker compose -f dev/compose.yaml down --volumes
```

### Project layout

| Path | Contents |
| --- | --- |
| `src/` | The app page: `dictionary.js` for the dictionary, `app.js` for Character Components, `archive-tools.js` for Dictionary Tools |
| `src-tauri/src/lib.rs` | App startup and the commands the page calls |
| `src-tauri/src/library.rs`, `mdict.rs`, `mdict/` | Opening dictionaries, word lookup, suggestions, and the MDict file reader |
| `src-tauri/src/protocol.rs` | Serves definitions and dictionary files to the entry frames |
| `src-tauri/src/settings.rs` | Saved settings: the library, dictionary order, and appearance |
| `src-tauri/src/entry-frame.html` | The frame each definition is shown in |
| `src-tauri/resources/` | Character Components data; `build.rs` compresses the large `dt.json` into the app |
| `src-tauri/mobile-folder/` | Android and iOS code: folder picker, text selection menu, and Back handling |
| `src-tauri/ios-share/` | The iOS Share extension and the script that adds it to the Xcode project |
| `web/` | The web version: WebAssembly reader, browser backend, and site build script |
| `dev/` | Docker files, browser tests, and the README screenshot script |
| `.github/workflows/release.yml` | Build/Release: tests, README screenshots, platform builds, and releases |
