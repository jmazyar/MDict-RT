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
- [Android and iOS](#android-and-ios)

## Download

| Platform | Installer or app | Portable, no installation |
| --- | --- | --- |
| **Windows** | [x64 or ARM64 installer](https://github.com/jmazyar/MDict-RT/releases/latest) | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-win64.zip) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-windows-arm64.zip) |
| **Linux** | [x64 or ARM64 AppImage](https://github.com/jmazyar/MDict-RT/releases/latest) | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-linux-x64.tar.gz) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-linux-arm64.tar.gz) |
| **macOS** | [Apple Silicon or Intel DMG](https://github.com/jmazyar/MDict-RT/releases/latest) | |
| **Android** | [Most phones (ARM64)](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-Android-arm64.apk) · [x86-64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-Android-x86_64.apk) | |
| **iOS** | [Simulator build only](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-iOS-simulator.zip) | |
| **Web** | [Open in your browser](https://jmazyar.github.io/MDict-RT/) | [Static site ZIP](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-web.zip) |

Direct links always download the newest version. For installers, AppImages, and DMGs, pick the file for your computer on the [latest release](https://github.com/jmazyar/MDict-RT/releases/latest) page, which lists each download with its architecture, package type, and size, the recommended file first. Older versions are under [all releases](https://github.com/jmazyar/MDict-RT/releases).

### Installation notes

On Windows, use an installer for a standard installation, or extract the portable ZIP and run `MDict-RT.exe` directly. The computer must have the Microsoft Edge WebView2 Runtime, which is already present on most current Windows systems.
Windows packages list Javad Mazyar as publisher. The macOS and iOS app bundles include the creator credit in their metadata.

On Linux, use the smaller executable archive if your system already has GTK 3, WebKitGTK 4.1, and the Ayatana AppIndicator runtime. Extract it and run `./mdict-rt`. The AppImage includes additional libraries and keeps settings beside the downloaded file. On macOS, copy the app out of the mounted DMG before opening it.

The app creates `mdict-data` beside the executable and stores the selected dictionary folder and dictionary order in `mdict-data/settings.json`. If it cannot write there, for example after an installer put it in Program Files, it keeps them in your user app data folder instead. On Windows and Linux, the embedded browser stores its cache under `mdict-data/webview`. On macOS, the embedded browser uses an in-memory profile.

If you have an `M Dict` folder next to the executable, the app opens it the first time you run it. Dictionary files are read in place.

## Using the dictionary

1. Start MDict-RT and click **Choose folder…**, or **Choose files…** to open individual dictionaries.
2. Select the folder that holds your MDict dictionaries. Every `.mdx` file in the folder and its sub-folders is loaded. Matching resource files (`name.mdd`, `name.1.mdd`, …) and files next to the `.mdx` (for example its `.css`) supply images, sounds, and styles. With **Choose files…**, pick only the `.mdx` files. The app finds their matching files in the same folder.
3. Type a word. The word list on the left shows the headwords that start with what you type; press Enter or the blue search button, click a word, or use the arrow keys to see its definitions from every dictionary that contains it. A word chosen from the list goes into the search box, selected, so you can type the next word straight away. Typing always wins: a word you were moving to with the arrow keys is not looked up once you type. Clicking into the search box edits it as usual. The **‹** and **›** buttons at the left of the search box go back and forward through the words you looked up.

Your choice is remembered and reopened on the next start. Once dictionaries are loaded, **Choose folder…** and **Choose files…** move to **Settings**, which also shows what is open. After adding or removing dictionary files, restart the app or choose the folder again.

- Links between entries (`entry://`) open the linked word; use **‹** and **›** (or Alt+Left and Alt+Right) to go back and forward.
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

MDict-RT reads MDX dictionaries and MDD resource archives in MDict 1.x, 2.x, and 3.0 formats. The reader supports zlib, LZO, uncompressed blocks, and built-in index and block encryption. Dictionaries that require a registration code remain unsupported. A damaged file is reported instead of being read: single blocks and records are limited to 256 MB on the desktop and 64 MB on phones and in the web version, a file's headwords to four times that, and its header to 16 MB. A block that holds more or less data than it declares is also reported as damaged. Dictionary Tools creates archives in MDict 2.0 format.

The **Character Components** tab contains the built-in Chinese character component search: pick components from the on-screen keyboard, or type them, to find characters that contain them.

### Word index

- **Word groups:** with an empty search box, the index shows groups instead of a list: **#** for words that start with a digit or symbol, then one group for each letter, with the number of words in each. Choose a group to see the groups under it (A, then Ab, then Abs, …). A group with 50 words or fewer lists its words. This works the same with **All dictionaries** as with one. An index with more than 400 first letters, as in Chinese, stays a plain list.
- **Path:** the path above the index, such as **All › A › Ab**, shows the groups you chose; choose a step to go back up. While a word is open, the path shows the groups that word is in; while you type, it is hidden. Choose a step to see that group without closing the word. Typing or following a link goes back to the list.
- **Word list:** the list shows 50 words of the whole index at a time. **▲** above it shows the 50 words before them and **▼** below it the 50 after, like turning pages; so do the Up and Down keys past either end.
- **Words from:** when more than one dictionary is loaded, this menu above the index limits the groups and the list to one dictionary, to go through its entries one by one. That dictionary's definition is then shown first.

## Web version

The web app uses WebAssembly to read MDict 1.x, 2.x, and 3.0 dictionaries in a browser. Choose a folder, or select the `.mdx` files with their matching `.mdd` files and sidecar resources. A web page can only read the files you select, so it cannot find `.mdd` files for you. If you leave them out, use **Add .mdd files…** or **Choose files…** to add them to the open dictionaries. The browser reads them locally, including images, pronunciation audio, and CSS. Dictionary scripts, such as expandable sections, run in an isolated frame without network access. The desktop-only tools are unavailable in the web version. Select your files again after refreshing the page.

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

## Android and iOS

The mobile app opens directly to Dictionary. Tap **Choose folder…** and select the folder containing your dictionaries in the system picker. The app copies the dictionaries in it into private storage: each folder that holds an `.mdx` file, with its subfolders, MDD files, and sidecar assets such as CSS and JavaScript. Other files are not copied, so choosing a large folder such as Download copies only its dictionaries. If there are no dictionaries, or not enough free space, the app says so before copying anything. Files that are only in iCloud Drive are downloaded first. Your original folder is left in place. Lookups work offline after the copy. To pick up edits to the source folder, select it again. Imports from older versions remain available until you select a different library. Once dictionaries are loaded, **Choose folder…** is in **Settings**. On Android, select text in any app and choose **MDict-RT** from the text selection menu, or share text to **MDict-RT**. On iOS, share text to **MDict-RT** from the Share menu. Inside MDict-RT, long-press a word: on Android the menu starts with **Look up**, **Copy**, and **Select all**, followed by the usual items such as **Share**; on iOS 16 and later it starts with **Look up**. When more than one word is selected, the menu is the usual system menu, without MDict-RT's own item. Tapping the search box opens the word index. Tap **Word index** or **Definitions** to switch views and use **Jump to dictionary** to switch sources.

Scrolling down a definition hides the search area, and it stays hidden while you read. Tap **Word index** to show it again, or **Search** to show it with the keyboard open and the word selected, ready to type a new one. On Android, the back gesture closes Settings or About, goes from a definition to the word search with the keyboard open and the word selected, so you can type a new one straight away, and then leaves the app. It does not step back through the word groups. On iOS, swipe from the left edge of the screen for the same steps, except leaving the app.

Android and iOS omit Character Components and Dictionary Tools.
