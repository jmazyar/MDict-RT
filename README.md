# <img src="src-tauri/icons/icon.png" width="36" height="36" alt="" align="top"> MDict-RT

MDict-RT is an offline dictionary for MDict files (`.mdx` and `.mdd`), for Windows, macOS, Linux, Android, iPhone and iPad, and your web browser. It is created by Javad Mazyar and built with [Rust](https://www.rust-lang.org/) and [Tauri v2](https://v2.tauri.app/).

[![Latest build](https://img.shields.io/github/release-date/jmazyar/MDict-RT?label=latest%20build&logo=github)](https://github.com/jmazyar/MDict-RT/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/jmazyar/MDict-RT/total?logo=github)](https://github.com/jmazyar/MDict-RT/releases)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust-CE422B?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Built with Tauri v2](https://img.shields.io/badge/built%20with-Tauri%20v2-24C8D8?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![Web version built with WebAssembly](https://img.shields.io/badge/web%20built%20with-WebAssembly-654FF0?logo=webassembly&logoColor=white)](https://webassembly.org/)

<p align="center">
  <a href="#download"><img alt="Download" src="https://img.shields.io/badge/Download-2563EB?style=for-the-badge&logo=github&logoColor=white"></a>
  <a href="https://jmazyar.github.io/MDict-RT/"><img alt="Open in your browser" src="https://img.shields.io/badge/Open%20in%20your%20browser-654FF0?style=for-the-badge&logo=webassembly&logoColor=white"></a>
</p>

<p align="center">
  <img src="docs/screenshots/desktop.png" height="360" alt="MDict-RT on the desktop, showing a word from four dictionaries">
  <img src="docs/screenshots/phone.png" height="360" alt="A definition on a phone">
</p>

<details>
<summary>More screenshots</summary>

<p align="center">
  <img src="docs/screenshots/desktop-dark.png" width="720" alt="The dark theme on the desktop">
</p>
<p align="center">
  <img src="docs/screenshots/settings.png" width="720" alt="Settings, with the dictionary folders in order">
</p>
<p align="center">
  <img src="docs/screenshots/settings-lookup.png" width="720" alt="Settings for looking up, with the dictionary opened first">
</p>
<p align="center">
  <img src="docs/screenshots/phone-groups.png" width="200" alt="The word index groups on a phone">
  <img src="docs/screenshots/phone-index-dark.png" width="200" alt="The word index on a phone in the dark theme">
  <img src="docs/screenshots/phone-dictionaries.png" width="200" alt="The dictionaries with the word, by folder, on a phone">
</p>

</details>

## Contents

- [Download](#download)
- [Getting started](#getting-started)
- [Looking up words](#looking-up-words)
- [Word index](#word-index)
- [Settings](#settings)
- [Phones](#phones)
- [Web version](#web-version)
- [Supported dictionaries](#supported-dictionaries)

The desktop app has two more tabs, for making and repairing dictionaries and for finding Chinese characters by their parts: see [Dictionary Tools and Character Components](dev/TOOLS.md).

## Download

| Platform | Installer or app | Portable, no installation |
| --- | --- | --- |
| **Windows** | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-windows-x64-setup.exe) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-windows-arm64-setup.exe) · [MSI (x64)](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-windows-x64.msi) | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-win64.zip) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-windows-arm64.zip) · [x64 .exe](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-windows-x64.exe) |
| **Linux** | [x64 AppImage](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-linux-x64.AppImage) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-linux-arm64.AppImage) | [x64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-linux-x64.tar.gz) · [ARM64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-portable-linux-arm64.tar.gz) |
| **macOS** | [Apple Silicon DMG](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-macos-arm64.dmg) | |
| **Android** | [Most phones (ARM64)](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-Android-arm64.apk) · [x86-64](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-Android-x86_64.apk) | |
| **iOS** | [iPhone and iPad (sideload)](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-iOS.ipa) · [Simulator](https://github.com/jmazyar/MDict-RT/releases/latest/download/MDict-RT-iOS-simulator.zip) | |
| **Web** | [Open in your browser](https://jmazyar.github.io/MDict-RT/) · [Install as an app](https://jmazyar.github.io/MDict-RT/web/?install) | |

The links download the newest build, also listed on the [release page](https://github.com/jmazyar/MDict-RT/releases/latest). If a link does not work, the release does not include that file yet.

### Installing

- **Windows:** run the installer, or extract the portable ZIP and run `MDict-RT.exe`. Windows needs the Microsoft Edge WebView2 Runtime, which most current Windows systems already have.
- **macOS:** for Macs with Apple silicon (M1 or later); there is no build for Intel Macs. Open the DMG and copy MDict-RT to your Applications folder before opening it.
- **Linux:** the AppImage runs on most systems. The smaller portable archive needs GTK 3, WebKitGTK 4.1, and the Ayatana AppIndicator libraries; extract it and run `./mdict-rt`.
- **Android:** download the APK and open it. Your phone may ask you to allow installing apps from your browser or file manager.
- **iPhone and iPad:** MDict-RT is not in the App Store. Download the `.ipa` and install it with a sideloading tool such as [AltStore](https://altstore.io/), [SideStore](https://sidestore.io/), or [Sideloadly](https://sideloadly.io/), which signs it with your Apple ID. With a free Apple ID, Apple lets an app installed this way run for 7 days at a time; AltStore and SideStore renew it for you. The Simulator build is for trying the app in Xcode's Simulator on an Apple Silicon Mac.

MDict-RT keeps its settings in an `mdict-data` folder beside the app, so a portable copy can be carried on a USB drive with its settings. If that folder cannot be written, for example after installing to Program Files, settings are kept in your user profile instead. Put a folder named `M Dict` with your dictionaries beside the app, and it is opened the first time you start MDict-RT. After a dictionary is opened the first time, the app also keeps its word list there (in `word-lists`), so later starts are much quicker; deleting that folder is safe, as the lists are made again. Phones keep these lists in the app's cache.

## Getting started

1. Start MDict-RT and click **Choose folder…** to open a folder of dictionaries, or **Choose files…** to open individual ones.
2. Every `.mdx` dictionary in the folder and its subfolders is opened. Their companion files are found automatically: `name.mdd`, `name.1.mdd`, and so on for images and sounds, and files beside the `.mdx`, such as its `.css`. With **Choose files…**, pick only the `.mdx` files.
3. Type a word.

Your dictionaries are read where they are, and reopened the next time you start the app. Once they are open, **Choose folder…** and **Choose files…** are in **Settings**, which also shows what is open. After adding or removing dictionary files, choose the folder again or restart the app.

## Looking up words

- The word list shows the headwords that start with what you type. Press Enter, click the blue search button, or click a word to see its definitions from every dictionary that has it. The Up and Down keys move through the list and look up each word.
- A word chosen from the list goes into the search box, selected, so you can type the next word straight away. Clicking into the search box lets you edit the word as usual.
- **‹** and **›** at the left of the search box (or Alt+Left and Alt+Right) go back and forward through the words you looked up, including words you reached through links in entries.
- The clock next to them opens **History**: the words you looked up, newest first. Tap one to open it again, the pin to keep it, × to remove it (Back and Forward then skip it too), or **Clear all**, which keeps the pinned words. Pinned words stay until you remove them, even when the history is full or not kept. The history is kept for the next start; to forget it when the app closes, turn off **Settings › Keep the history after closing the app**.
- Quotes, dots, hyphens and accents don't get in the way: typing `Kamehameha` finds “Kamehameha the Great.”, and `cafe` finds both *cafe* and *café*. A word typed exactly as a headword opens only that entry, so *ma* and *má* each open their own. The word index always lists the headwords as the dictionaries write them, so “Kamehameha the Great.” stays under # with the other headwords that start with a symbol.
- Numbered entries of a word, such as *bank (1)* and *bank (2)*, *bank 1* or *bank¹*, are all shown when you look up *bank*.
- If a word has no entry, **Did you mean** suggests words with a similar spelling.
- Turned on under **Searching** in Settings: **Include English base forms** shows the entries of a word's base form together with its own (*running* also shows *run*, *mice* shows *mouse*, *went* shows *go*), **Search anywhere in the headword** also lists headwords that contain what you type further in (`great` finds “Kamehameha the Great.”), and **Traditional = Simplified Chinese** makes `汉字` and `漢字` find each other.
- A word you type while the dictionaries are still loading is looked up as soon as they are ready.
- Each lookup opens the dictionary you opened last, if it has the word and **Open the last active dictionary** is on (the default); otherwise the one chosen under **Dictionary opened first** in Settings, or the first that has the word. Click a dictionary's title bar to open or close its section, or select it in the **Dictionaries** list on the right to jump to it. With **Show folders** on (the default), the list shows the dictionaries' file names under their folders (in bold), even when they are all in one folder; click a folder to fold it, or the **−**/**+** button at the right of its heading to fold or unfold them all. **Expand all** keeps several sections open at once, and **Collapse all** closes them again.
- Links, pronunciation buttons, pictures, and expandable sections in entries work as in other MDict apps, including links that a dictionary's own script opens, such as a link from a word form to its main entry. Older Speex (`.spx`) pronunciations play too.
- Right-click a selected word for **Look up**, **Copy**, or **Select all**. Hold **Shift** while right-clicking for the usual menu.
- **About dictionaries** shows the description of each open dictionary.
- **Always on top** keeps the window above other windows. **Hide to tray** hides it until you click the tray icon; the tray menu also has **Show MDict-RT** and **Quit**.

## Word index

- **Word groups:** with an empty search box, the index shows groups instead of a long list: **#** for words that start with a digit or symbol, then one group for each letter, with the number of words in each. Choose a group to see the groups inside it (A, then Ab, then Abs, …). A group of 50 words or fewer lists its words. Dictionaries with very many first letters, such as Chinese ones, show a plain list.
- **Path:** the path above the index, such as **All › A › Ab**, shows where you are; choose a step to go back up. While a word is open, the path shows the groups it is in. Choose a step to look around that group without closing the word.
- **Word list:** the list shows 50 words at a time. **▲** shows the 50 before them and **▼** the 50 after, like turning pages; the Up and Down keys do the same past either end.
- **Words from:** with more than one dictionary open, this menu limits the index to one dictionary, so you can go through its entries one by one. That dictionary's definition is then shown first.

## Settings

- **Theme:** Teal, Blue, Purple, Rose or Orange, each light or dark. Teal light is the default.
- **Text size** of the definitions.
- **Dictionary names:** show each dictionary's filename (the default) or its title above its definitions.
- **Dictionaries → Order and visibility:** with **Show folders** on (the default), the list shows your dictionary folders, with how many dictionaries each holds (hover for their names). **Move up** and **Move down** move a whole folder, and **Hide** hides all its dictionaries. A folder that holds just one dictionary and is named after it, such as `Sample Dictionary 2024/Sample Dictionary 2024.mdx`, counts as part of the folder above it. Turn **Show folders** off to list the dictionaries themselves by filename (hover for the title) and move or hide them one by one. Sort them by folder (the default), title, filename, or number of entries. **Hide** leaves a dictionary out of lookups, the word index, and About pages without removing it; **Show** brings it back. Both are remembered for each dictionary folder.
- **Tapping/Clicking a word in an entry looks it up:** look up any word in a definition with one tap or click. Links and buttons in entries still work as before.
- **Dictionary opened first:** **First dictionary** (the default) opens the first dictionary that has the word; or choose one of your dictionaries to open whenever it has the word.
- **Open the last active dictionary (until restart)** (on by default): the dictionary you last opened stays open for the next word you look up (typed, picked from the list, or clicked in a definition), if it has the word. It is forgotten when the app closes.
- **Keep the history after closing the app** (on by default): the words in **History** (and Back) are still there the next time you open the app. Turning it off forgets them.
- **Searching:** **Ignore punctuation**, **Ignore accents** and **Suggest similar spellings for words not found** are on by default; **Include English base forms**, **Search anywhere in the headword** and **Traditional = Simplified Chinese** are off (the Chinese character table is only loaded when it is on). Changing punctuation, accents or Chinese reads the dictionaries again.
- **About:** the date the app was built, who made MDict-RT, what it is built with, and **Sponsor** and **PayPal** links. **Check for updates** opens the release on GitHub, which always has the newest build, so you can download it. Each opens in your browser.

## Phones

**Opening dictionaries:** tap **Choose folder…** and pick the folder with your dictionaries.
- The app reads the dictionaries where they are, so they take no extra space. It only reads the folder: nothing in it is changed. **Settings** shows the folder's name.
- Dictionaries you add, replace or delete in the folder are picked up the next time the app starts. On Android the app opens right away with the dictionaries it had last time, then checks the folder and reloads once if anything changed.
- You can pick a large folder such as Download: the app only looks at the folders that hold an `.mdx` file, with their companion files and subfolders. Files with names it cannot use are skipped.
- On iPhone, dictionaries stored only in iCloud Drive are downloaded to the phone first. Files that cannot be downloaded at the moment, for example without a connection, are left out until the next start.
- If the folder is moved, renamed or removed, or the app may no longer read it, the app says so: choose the folder again.
- Some folders, such as ones in cloud storage on Android, cannot be read where they are. The app then asks whether to copy the dictionaries into its own storage, and how much space that needs. A copy does not follow changes to the folder: choose the folder again to copy new dictionaries. The copy is deleted when you choose another folder.
- **Updating from an earlier version:** earlier versions always kept a copy of your dictionaries. The app goes on using that copy until you choose your folder once more; from then on it reads the folder itself and deletes the old copy, which frees the space.

**Looking up words from other apps:**
- On Android, select text in any app and choose **MDict-RT**, or share text to **MDict-RT**.
- On iPhone, share text to **MDict-RT** from the Share menu.

**Inside the app:**
- Long-press a word for **Look up**, **Copy**, and **Select all**.
- Tap **Word index** or **Definitions** to switch views, and tap **Dictionaries** to open a list from the bottom of the screen, with the dictionaries that have the word inside their folders. Tap one to go to its definition. Tap a folder to fold it, or the **−**/**+** button at the top to fold or unfold them all; the list stays open.
- When the app starts, the keyboard opens straight away: type a word while the dictionaries load, and it is looked up when they are ready.
- A definition opens with the search bar out of the way so you can read. It slides away when you scroll down. Scrolling back up to the top keeps it hidden; pull down once more at the top to bring it back. On a short definition that does not scroll, swipe down to show it or up to hide it. While it is hidden, Back and Forward sit next to **Search** and **Word index**. Tap **Search** to bring it back with the keyboard open and the word selected, ready to type a new one, or **Word index** to see the index.

**Back:** the Android back gesture closes the **Dictionaries** list, Settings or About, then goes from a definition to the search bar with the keyboard open, and then leaves the app. On iPhone, swipe from the left edge of the screen for the same steps.

Character Components and Dictionary Tools are only in the desktop app.

## Web version

[Open MDict-RT in your browser](https://jmazyar.github.io/MDict-RT/): nothing to install, and your dictionaries never leave your computer.

- Choose a folder, or select the `.mdx` files together with their `.mdd` files and other companion files. A web page can only read the files you select, so it cannot find missing `.mdd` files by itself. If you left them out, use **Add .mdd files…** or **Choose files…** to add them.
- Images, pronunciations, and styles work as in the app. Scripts in dictionaries run without network access.
- Select your files again after reloading the page.
- Character Components and Dictionary Tools are only in the desktop app.

### Install as an app

The web version can be installed as an app (a PWA), with its own icon and window, and then works offline. [Open the install page](https://jmazyar.github.io/MDict-RT/web/?install) and click **Install**. If your browser does not show that button:

- **Android (Chrome):** menu **⋮ › Install app** or **Add to Home screen**.
- **iPhone and iPad (Safari):** **Share › Add to Home Screen**.
- **Mac (Safari):** **File › Add to Dock**.
- **Windows, macOS, Linux (Chrome or Edge):** the install icon in the address bar.

The installed app keeps only its own files, never your dictionaries: choose your dictionary files each time you open it. It updates itself the next time it is opened with an internet connection after a new release.

## Supported dictionaries

- MDX dictionaries and MDD resource files in MDict 1.x, 2.x, and 3.0 formats, including encrypted indexes.
- Dictionaries that need a registration code are not supported.
- MDict-RT works completely offline and never connects to the internet while you look up words. Dictionary pages cannot load trackers or scripts from websites. Pronunciations that a dictionary plays from a website stay silent; [download them once with Dictionary Tools](dev/TOOLS.md#downloading-online-pronunciations) to play them offline.
- If a file's index is damaged, the file is reported instead of opened, so it cannot slow down or crash the app. If only some of its entries are damaged, the dictionary opens and only those entries show an error; you can [repair it with Dictionary Tools](dev/TOOLS.md#repairing-a-damaged-dictionary).

## Credits

The Traditional and Simplified Chinese character table comes from [OpenCC](https://github.com/BYVoid/OpenCC) (Apache License 2.0; see `src-tauri/resources/OpenCC-LICENSE.txt`).
