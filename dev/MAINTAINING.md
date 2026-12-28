# Maintaining MDict-RT

Everything for developers and maintainers: how to test, build, and release MDict-RT, how it works inside, and how the repository is laid out. The [README](../README.md) and [TOOLS.md](TOOLS.md) are only for people who use the app.

- [Tests](#tests)
- [Build/Release workflow](#buildrelease-workflow)
- [Release notes with an annotated tag](#release-notes-with-an-annotated-tag)
- [GitHub Pages](#github-pages)
- [Android signing](#android-signing)
- [Building on your own computer](#building-on-your-own-computer)
- [Technical notes](#technical-notes)
- [Project layout](#project-layout)

## Tests

All tests run on GitHub, so nothing needs to be installed to test a change. Open **Actions → Build/Release → Run workflow** and untick the platforms: nothing is built or published. The **Tests** job runs:

- the Rust unit tests (`cargo test --manifest-path src-tauri/Cargo.toml`)
- `dev/tests/test_app.py`, which checks the app page in Chromium, Firefox, and WebKit with a stand-in for the Tauri backend, including a library in two folders: folding the dictionary list's folders, and which dictionary opens first
- `dev/tests/test_web.py`, which checks the web version, built from the current code, with small generated dictionaries

## Build/Release workflow

Releases are started by hand only; pushing a tag does not start a build. Open **Actions → Build/Release → Run workflow** ([release.yml](https://github.com/jmazyar/MDict-RT/actions/workflows/release.yml)). Choose a branch or tag to build, enter a tag or leave it empty, then tick what to run: **Update README screenshots** and the platforms. Everything is ticked by default. The tests always run.

- With any platform ticked, the run publishes a release of those platforms under **GitHub Releases**, once the tests, the selected builds and the uploads succeed. An empty tag publishes the next patch version, starting at `v0.0.1`. The packages are also kept as **Artifacts** on the run.
- With **Build and test only, without a release or version tag** ticked (the first box, off by default), the ticked platforms are built and tested the same way, but no release, tag or GitHub Pages update is made: the packages are only kept as **Artifacts** on the run. They carry the version the next release would get (or the tag entered), and such a run has a queue of its own, like a test run.
- With no platform ticked, the run only runs the tests and, if ticked, updates the screenshots. Nothing is built or published.

| Option | What it does |
| --- | --- |
| **Update README screenshots** | Takes the screenshots with sample dictionaries (`dev/tests/screenshots.py`), and commits them to `docs/screenshots` in your name, only when every test passes. When publishing, the README pictures then show the version being published. |

Every run starts with the **Tests** job: Rust unit tests, a web build from the current code, and the browser tests in Chromium, Firefox, and WebKit. When **Web** is ticked, the **Web package** job packages and publishes that same tested build (the `web-build` artifact), so the web version is built only once. The platform builds start only after the tests pass, and the release is created only when the tests and all selected builds pass. A run that only tests, or builds without a release, has a queue of its own, so it never pushes a waiting release out.

The screenshots are also kept with every run, as the **screenshots** artifact. Rust and Gradle build caches make repeated runs faster.

macOS (Apple Silicon only) and iOS are built one after the other on a single Mac runner (the **Build macOS and iOS** job), since Mac runners are the scarcest; iOS is still built when the macOS build fails. When GitHub has no Apple silicon Mac free and that job ends without starting, the same steps run on `macos-15-intel` (**Build macOS and iOS (Intel Mac)**), which builds the same Apple silicon macOS and iPhone apps, but not the iOS Simulator app, which is for Apple silicon Macs: after the release is published, **Add the iOS Simulator app** builds it on `macos-15` with the same steps, uploads it, and writes the release's download guide again. It does not hold the release back: if no Apple silicon Mac comes, that release has no Simulator ZIP. It holds the `mdict-release` concurrency group while it waits, so the next release run starts after it. A Mac job that started and failed is not repeated on the Intel Mac. The Apple silicon job has `continue-on-error`, so a job that never got a Mac does not mark the run as failed; instead **macOS and iOS result** fails the run when neither Mac job built everything (the Apple silicon job reports that in its `built` output, set by its last step). When that check failed only because neither Mac job ever got a Mac, the **Retry the Mac builds** workflow (`mac-retry.yml`, started when a Build/Release run ends) waits 10 minutes and reruns the Apple silicon job with every job after it, keeping the finished builds; it retries at most twice (up to the run's third attempt) and never retries a Mac job that got a Mac and failed. The release is created only when the tests, every selected build and, for macOS and iOS, one of the two Mac jobs succeeded; the upload, Simulator and Pages jobs check the result of the job before them, so a job that was replaced cannot leave an empty draft or skip the upload. The Mac jobs stop after 90 minutes (the Simulator job after 60), so a stuck runner cannot hold the group for hours. Both Mac jobs share one Rust cache (`shared-key: apple`).

Version tags:

- With a blank tag, the run takes the newest published release and adds one to its last number, so `v0.0.1` is followed by `v0.0.2`.
- A tag such as `v0.2` sets the native package version to `0.2.0`.
- For releases, a new tag points to the commit being built, and an existing tag must already point to that commit. Published releases are protected from replacement.

`Cargo.lock` is kept in step by the workflow: its first job runs `cargo update --workspace` for `src-tauri` and `web/reader`, which adds crates newly named in a `Cargo.toml` and drops removed ones without upgrading anything else. When that changes a lock file, it commits **Update Cargo.lock** to the branch in your name, and every later job builds that commit. So a new dependency needs no local `cargo` run; pull afterwards to get the commit. Started from a tag, the run stops instead, since it cannot commit there. The tests use `--locked`, so they still catch a lock file that does not match.

Avoid pushing changes to `.github/workflows` while a release is building: GitHub then refuses to let the run create the new tag. The run says so, and you can either start it again from the latest commit or push the tag yourself and re-run the failed jobs.

Each run's packages stay downloadable as **Artifacts** on the run for a while, which is handy for testing a phone build. The Android artifacts are ZIPs: **MDict-RT-Android-arm64** for most Android phones, **MDict-RT-Android-x86_64** for an x86-64 device or emulator. Extract the ZIP and install the APK inside. **iOS** gives **MDict-RT-iOS** (the unsigned `.ipa`) and, when an Apple silicon Mac built it, **MDict-RT-iOS-simulator**; after the Intel Mac, the Simulator ZIP is only attached to the release later. Releases attach the APKs and the `.ipa` directly.

## Release notes with an annotated tag

The workflow creates the tag on the commit it builds. To put your own notes above the download guide, create and push an annotated tag first, then run the workflow from that tag (or from the commit it points to) and enter the same tag. Both short tags such as `v0.2` and full tags such as `v0.2.0` are supported. No changelog is added.

```bash
git tag -a v0.2.0 -m "Summarize the changes in this release"
git push origin refs/tags/v0.2.0
```

To remove a tag, delete it locally and, if you pushed it, delete the remote tag. Manage any corresponding GitHub release separately from its release page.

```bash
git tag -d v0.2.0
git push origin --delete refs/tags/v0.2.0
```

## GitHub Pages

Set **Settings → Pages → Build and deployment → Source** to **GitHub Actions**. This works on the free plan for a public repository.

The workflow deploys the site after publishing a release with **Web** selected, when the run uses the default branch or an allowed tag. Ordinary commits leave the site as published.

If GitHub rejects a tag deployment, open **Settings → Environments → github-pages → Deployment branches and tags**. Choose **Selected branches and tags**, add a **Branch** rule for the default branch and a **Tag** rule for `v*`, then rerun the failed deployment job.

The web build writes the site to `docs/web`, which is not kept in the repository. It is built once, in the **Tests** job; the **Web package** job takes that build (the `web-build` artifact, kept for a week) and adds it to the checked-out `docs/`. Pages publishes `docs/` (the redirect page and the built site) from the workflow artifact. `web/build.mjs` adapts the app page for the web. If a change to `src/index.html` means one of its edits no longer applies, the build stops with an error instead of producing a broken site.

## Android signing

The workflow signs APKs with a temporary key by default, so a new build cannot update an existing install. To support updates, set the repository Actions secrets `ANDROID_KEYSTORE_BASE64` (a base64-encoded PKCS#12 keystore with the alias `mdict`) and `ANDROID_KEYSTORE_PASSWORD`, then keep using that key for every later build.

iOS only runs apps signed with a certificate from Apple, so there is no do-it-yourself key as on Android. The workflow builds the iPhone app unsigned (`tauri ios build --no-sign --target aarch64`, packed from the Xcode archive into `MDict-RT-iOS.ipa`), and users install it with AltStore, SideStore, or Sideloadly, which sign it with their own Apple ID; with a free Apple ID it runs for 7 days at a time. Signed builds for TestFlight or the App Store would need an Apple Developer Program membership, a distribution certificate and provisioning profile as secrets, and Apple's review. Google Play uploads require a signed Android release bundle.

## Building on your own computer

GitHub Actions builds every platform, so none of this is needed for a release. To build locally, install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and Tauri CLI 2.13.

Desktop, from the repository root; the packages are written to `src-tauri/target/release/bundle/`:

```bash
cargo tauri build
```

Web, with Node.js (the workflow uses 26, the current LTS) and `wasm-bindgen-cli` 0.2.130 also installed, and optionally Binaryen's `wasm-opt` (the workflow uses `version_133`), which makes the reader smaller; then open `http://localhost:8080`:

```bash
rustup target add wasm32-unknown-unknown
cargo build --locked --release --target wasm32-unknown-unknown --manifest-path web/reader/Cargo.toml
node web/build.mjs
python3 -m http.server 8080 --directory docs
```

Android and iOS:

```bash
# Android with JDK, SDK, and NDK installed
cargo tauri android init
# The icons go to a temporary folder, so the ones kept in src-tauri/icons stay as they are.
cargo tauri icon src-tauri/icons/icon.png --output /tmp/mdict-icons
android_res=src-tauri/gen/android/app/src/main/res
cp -R /tmp/mdict-icons/android/. "$android_res/"
for icon in ic_launcher ic_launcher_round; do
  cp src-tauri/icons/android-launcher.xml "$android_res/mipmap-anydpi-v26/$icon.xml"
done
cargo tauri android build --debug --apk --target aarch64 x86_64

# iOS simulator on macOS with Xcode
cargo tauri ios init
cargo tauri icon src-tauri/icons/icon.png
cargo tauri ios build --no-sign --target aarch64-sim
```

Desktop builds use the identifier `com.dictr.mdict-rust`. Android and iOS use `com.dictr.mdictrust`. Keep these: changing them would lose the settings and the private dictionary storage of existing installs.

## Technical notes

### Dictionary files

- The reader (`src-tauri/src/mdict.rs`, `mdict/v3.rs`) handles MDX and MDD in MDict 1.x, 2.x, and 3.0: zlib, LZO, and uncompressed blocks, and index and block encryption. Dictionaries that need a registration code are not supported. The web version compiles the same reader to WebAssembly (`web/reader`).
- Limits against damaged files: one block or record is at most 256 MB on the desktop and 64 MB on phones and on the web (`MAX_RECORD_SIZE`); a file's headwords together four times that (`MAX_KEY_DATA`); the header 16 MB. Every block must unpack to exactly its declared size. Allocations use `try_reserve`, so a size that cannot be allocated is an error, not a crash.
- A damaged index stops the file from opening. A damaged block only fails the records in it: lookups show an error for those entries, and Dictionary Tools extraction (`extract` in `archive_tools.rs`) skips them, lists them in `damaged.txt` with the reason, and adds a project note, so building the project repairs the dictionary. Extraction fails only if nothing can be read.
- Decompressed record blocks are cached per file: at most 16 blocks and 16 MB on the desktop, 4 MB on phones and on the web, always keeping the newest block.
- Dictionaries are read in parallel, at most 4 at a time on the desktop and 2 on phones (`MAX_LOAD_THREADS` in `library.rs`). `.mdx` files are found up to 6 folders deep (`MAX_SCAN_DEPTH`).
- Dictionaries hidden in Settings are kept per library in `hidden_dictionaries` (beside `dictionary_orders`), applied when the library opens, and set later with `set_hidden_dictionaries`. `Library::searched`, `lookup`, and `similar` skip them (the web worker's `searched` does the same); the page also leaves them out of About and the **Words from** menu.
- Opening a library reads only the `.mdx` headwords. Each dictionary's `.mdd` files are indexed on first use, and a background thread reads those of the shown dictionaries right after loading (`prepare_resources`), so the word list is ready sooner and the first pictures and sounds do not wait. It stops when another library is opened. Each open gets a number (`OPENED` in `lib.rs`): an older open that finishes after a newer one is discarded, and the page ignores its answer too (`openRequest`). A dictionary's icon is only looked for when its About page asks for it (`mdict://…/<id>/?icon`). A `.mdx` is opened once: the file its index was read from is kept open for its records. A `.mdd` opens on its first record read, so a large library does not reach the open-file limit of phones (about 256).
- All file access of the library and the reader goes through `files.rs` (`open`, `read`, `is_file`, `is_dir`, `children`), so the phone app can read a folder through Android's document access (see Phones). `children` returns whether each entry is a folder from the listing itself. Files read whole, such as a stylesheet beside a dictionary, are at most 256 MB (`MAX_READ`).
- The page gets each dictionary's path relative to the opened folder (`Library::info`; on the web, `relativePath` in `web/worker.js`), or the full path for individually chosen files. `findListingFolders` in `dictionary.js` turns them into the folders shown in **Order and visibility** and in the dictionary jump list (`renderJumpTree`, used for the desktop sidebar and the phone sheet `#dictionary-sheet`); both follow **Show folders** (`group_folders`). In Settings the order is kept as `orderItems` (one per dictionary, with its hidden flag); with folders shown, `gatherFolders` keeps each folder's dictionaries together and the list shows one row per folder, which **Move up**, **Move down** and **Hide** apply to as a whole. The jump list shows folder names at the size of the dictionary names, in bold. Folders are shown even when all dictionaries are in one. Its heading has a −/+ button (`updateFoldButtons`) that folds or unfolds every folder. The list marks no dictionary as the current one, on desktop or phones. The phone sheet closes only on a tap on its backdrop above it (`event.target === sheet`), since folding makes it shorter under the finger.
- `@@@LINK=` redirects are followed up to 5 steps, in the app and on the web.
- Dictionary Tools writes MDict 2.0. When building an MDX it keeps only the headwords and the position of each definition in `entries.txt`, and reads each definition again while writing.

### Entries and audio

- Each definition is shown in its own frame (`src-tauri/src/entry-frame.html`), served through the `mdict://` protocol (`protocol.rs`), which only serves files inside the dictionary's folder, and never the `.mdx` or `.mdd` files themselves. Dictionary scripts and styles run inside the frame. On the web the frames use `srcdoc`, and the page's `frame-src 'none'` policy, added by `web/build.mjs`, stops their scripts from opening other pages.
- Phones at startup: `focus_startup_lookup` is called as soon as the saved library starts opening, so the keyboard is open while it loads (the word typed is looked up when it is ready), and once more after loading if nothing was typed. It does not focus while the folder picker is open (`data-choosing` on the page). Before the first library, choosing a folder shows **Loading dictionaries…** in place of the welcome screen, and the welcome screen comes back if the choice is cancelled.
- History (`history`, `historyIndex` in `dictionary.js`): Back and Forward walk the words looked up; the clock button opens the History dialog (`renderHistory`), the distinct words newest first. Removing a word (`removeFromHistory`) takes out all its visits and merges visits of one word that end up side by side. When the word shown is removed, `historyIndex` becomes a half step (such as 1.5) between the words around it, and `historyStep` rounds it the right way for Back and Forward. Pinned words (`pinned`, newest pin first) keep their place in the list, which follows the history newest first (pinned words no longer in it come last), and stay until removed by hand: **Clear all** removes only the visits of unpinned words, the 500-word limit trims only the visits, and they are saved (`pinned_history` in settings.json, `mdict-web-pinned` on the web) even with the history not kept. With **Keep the history after closing the app** on (the default, `keep_history`), the words are saved half a second after each change (`saveHistory` → `save_history`) in `history` in settings.json, at most 500 (`HISTORY_LIMIT`); at the next start `restoreHistory` puts them back with `historyIndex` half a step after the newest, so Back opens it. Turning the setting off makes `save_preferences` forget the saved words. The web version keeps them in localStorage (`mdict-web-history`).
- Phones (`setReadingMode` in `dictionary.js`): `lookup` hides the search area and status line unless the search box has focus (typed and searched, tapped in an entry, chosen from the word index, history or a link), so a definition opens ready to read. Scrolling down more than 24px hides them again. Scrolling up to the top keeps them hidden; a further pull down at the top shows them (`swiped`, which ignores a swipe within 250 ms of the definitions moving, so the swipe that scrolled to the top does not count), as do **Search**, **Word index** and Back. They hide at once with a negative `margin-top` of their measured height (`--topbar-height`, `--status-height`) and `visibility: hidden`, and slide back in 0.15 s. Scrolls the page makes itself (a new page starting at the top in `resetDefinitions`, jumping to a dictionary) reset `lastDefinitionScroll`, so they do not count as the reader scrolling. A swipe is a vertical move of 40px (touches over an entry come from its frame as a `swipe` message); a swipe up hides them when the definitions cannot scroll. While they are hidden, the phone row shows its own Back and Forward (`#mobile-back`, `#mobile-forward`), kept in step by `updateHistoryButtons`. The Dictionaries sheet is padded by the safe-area insets on its sides, clear of a camera hole in landscape.
- Searching (`search_key.rs`, mirrored in `web/worker.js`): with **Ignore punctuation**, **Ignore accents** (both on by default) and **Traditional = Simplified Chinese** (off; `ignore_punctuation`, `ignore_accents`, `chinese_variants` in `Appearance`), a word's key drops Unicode punctuation and symbols (`\p{P}`, `\p{S}`) and collapses spaces; drops accents on Latin, Greek and Cyrillic letters (after NFD, keeping й) and Hebrew and Arabic vowel marks, but not Indic vowel signs or Japanese dakuten; and maps Traditional characters to Simplified with `resources/traditional-simplified.txt` (OpenCC's `TSCharacters.txt`, first form, chains flattened; Apache 2.0, `resources/OpenCC-LICENSE.txt`), whose table is only built (or, on the web, downloaded) when the option is on. A key left empty keeps the word as it is. Each dictionary keeps two sorted lists: `index`, the headwords as written (trimmed, lowercase), which the word index, `browse` and `groups` use whatever the settings, so “Word.” is listed under “ (# on the page); and `folded`, only the headwords whose key differs from that, by key (empty when no option is on). Loading asks `Folding::changed_word` for every headword, so each step of the key (accents, Chinese, punctuation) first checks, without making a new string, whether it would change anything (`has_accents`, `has_punctuation`), and most headwords cost no new string; a test compares the keys with running every step. Searches use both (`starting`, `equal`): `suggest` merges the headwords starting with the typed text and those whose key starts with its key, sorted by key then spelling; `similar` compares a headword in `folded` by its key only. A lookup uses the entries spelled like the word when a dictionary has any, else all whose spelling or key equals the word's key, then the word's numbered entries ("bank (1)", "bank 2", "bank¹"; `entry_number`, found in the `index` ranges after the word, and after its key, that start with a space, bracket or digit, and with a superscript digit), by number (`Dictionary::matching`). The options are read when a library opens (`open_folder`/`open_files` from the settings; on the web `backend.js` passes them to the worker), so the page opens the library again when they change. The page finds a word's groups from its lowercase spelling. **Search anywhere in the headword** (off; `search_anywhere`, not an index option) passes `anywhere` to `suggest_words`: when fewer than the limit start with the text (2+ characters), `Library::containing` adds headwords that contain it after their start, in index order, scanning every headword of the searched dictionaries. **Include English base forms** (off by default; `baseForms` in `dictionary.js`: irregular forms, then endings) sends the candidates as `also` to `lookup_word` (`Library::lookup_with`, at most 12): their entries follow the word's own in each dictionary, sharing one set of entries already shown. **Suggest similar spellings** (on) gates `similar_words` on the no-entry page.
- The dictionary opened for a word, each only when it has the word: the one the word index shows; with `open_last` (on by default) the one whose section was last opened by hand (`lastOpenedFile`, set in `openSection`, kept until the app closes); the one chosen under **Dictionary opened first** (`open_first`, its file as the library lists it, kept when another library is open); else the first. When that is not the first section, it is scrolled into view.
- Blocking websites in entries: the frame's policy (`ENTRY_CSP` in `protocol.rs`; on the web the policy in `web/backend.js`) loads and connects only to the dictionary's own files, and the app page's `frame-src` keeps a frame from navigating to a website. `remove_web_hints` drops `<meta http-equiv="refresh">` and DNS-prefetch, preconnect, prefetch and prerender links, which a policy may not cover (the web version drops all `meta` tags and such links), and `entry-frame.html` turns DNS prefetching off. Refused requests are dropped silently; nothing is shown for them.
- An entry's frame is created when its section first opens, so a word found in many dictionaries does not load every entry at once. `lookup_word` returns only the dictionary ids; `definition` builds each entry from the last lookup when it is shown.
- `sound://` links and audio players play MP3, WAV, OGG, and M4A from the MDD files. Speex (`.spx`) is decoded to WAV (`audio.rs`, and `decodeSpeex` in the web reader), since web views cannot play it; a decoder panic is caught, which is why the release profile keeps `panic = "unwind"`.

- Dictionary scripts often open an entry with `location.href = "entry://word"` (or `location.assign`, `location.replace`, `window.open`), which a web view does not follow. `redirect_navigation` (`protocol.rs`, mirrored as `redirectNavigation` in `web/backend.js`) rewrites those assignments and calls in served `.js` files, and in an entry's scripts, `on…` attributes and `javascript:` links (not its text, which may show code), to `__mdictHref` and `__mdictGo`, which `entry-frame.html` defines: they follow `entry://`, `bword://`, `sound://` and `#anchor` like a tapped link, ignore websites, and load anything else as before. `var`/`let`/`const location` declarations, comparisons, and other objects' `location` properties are left alone. Links are followed by a click listener on the frame's document; as some entry scripts stop clicks inside a part they open (`stopPropagation`, `stopImmediatePropagation`, `cancelBubble`), `entry-frame.html` wraps those so a stopped click on a link is still followed, after the stopping listener returns (at once for a click made by a script), unless the entry called `preventDefault`.
- Online pronunciations (`online_sounds.rs`, desktop only): `scan_online_sounds` reads every entry for `http(s)` audio addresses, plus sound buttons (start tags with an `on…="…(this…)"` handler) when the dictionary's own scripts name a web server. Its own scripts are those its entries or its `StyleSheet` header load with `<script src>`, beside it or in its `.mdd` files, or else the `.js` files in its `.mdd` files; other scripts in the folder are left out. No dictionary or server is built in. At download time `prepare_sound_finder` reads the entries once (the download reuses the sounds found) and makes a page with the scripts as JSON data and `sound-finder.js`, served once at `mdict://…/sound-finder` with a policy that allows scripts and `eval` but blocks every connection (`default-src 'none'`, sandboxed, repeated in a `<meta>`). The tools page loads it in a hidden frame and sends the buttons in batches. The finder replaces audio and `<source>` `src`, `setAttribute`, and `Audio` (the ways the viewer can play a downloaded sound) with versions that only note the address, stubs out network access and navigation, runs the scripts, then makes each button in the page and calls its handlers; `setTimeout` callbacks run after the buttons, and addresses set once a promise settles are caught too. If the finder fails, the sounds written in the entries are still downloaded. The addresses are passed to `download_online_sounds` (`script_sound`; an `http` address is tried over `https` first). A script that never returns blocks the tools page; there is no way to stop it from outside. Each sound gets a key `<server>/<path>`. `download_online_sounds` fetches them 4 at a time with `reqwest` (the system's TLS on Windows and macOS; on Linux `rustls` with `ring` and the system's certificates, so the app does not need OpenSSL) into `<work folder>/<name>-sounds/resources/online/`, a normal MDD project, skipping files already there, so it resumes. 403, 404, and 410 count as missing (`missing.txt`); 25 network failures in a row stop the run. The project is built into `<name>.<N>.mdd` in that folder, for the user to put beside the dictionary, marked with the `MDictRTOnlineSounds` header so the next download keeps the same name. `protocol.rs` serves audio with the type found in its first bytes (`audio_type`), so a sound stored under another extension still plays. The same scan reports the entries' other `http(s)` addresses by kind (page, picture, style, script, file, from the tag and attribute around them; addresses written as text are skipped) and server, with an example headword, for Dictionary Tools to suggest fixes.
- Make sounds smaller (`smaller_sounds.rs`, desktop only): `make_sounds_smaller` extracts the `.mdd` with `archive_tools::extract` into `<work folder>/<name>-smaller/`, decodes each MP3/WAV with `symphonia` (pure Rust, `mp3`/`wav`/`pcm` features only), keeps mono as mono and stereo as stereo (more channels are mixed down to stereo), cuts silence at the end (`trim_end_silence`: samples below 100, about −50 dB, keeping 100 ms) and encodes CBR MP3 (joint stereo for two channels) at 32, 40, 48 or 64 kbps with `mp3lame-encoder` (LAME, compiled from the bundled C source by `cc`, so CI needs only the usual C compiler). A sound is replaced only when it gets at least 10% smaller. It runs on up to 8 threads, builds with `build_project` (the header, including `MDictRTOnlineSounds`, carries over), and deletes the extracted files. The source file is never written. LAME is LGPL: it is linked statically, which the LGPL allows here because the app's source is public and can be rebuilt against another LAME.
- To play them, `entry-frame.html` catches a script that sets an online `src` on an audio element (property, `setAttribute`, `new Audio`, or markup) and, when `play()` is called, posts `sound` with the local path `online/<server>/<path>` (the server's name in lowercase); `sound://http…` links and `<a href>` to audio files do the same. The page plays the downloaded copy from the `.mdd`, and nothing when there is none: the viewer never connects to the internet, and a sound that is missing or cannot be played is skipped without a message. Only Dictionary Tools uses the network: `download_online_sounds` connects when the user presses **Download sounds**.
- This lookup of online addresses in the sounds `.mdd` is the one thing only MDict-RT does; everything else the tools make works in any MDict app. The download keeps each sound at `online/<server>/<path>` (`Sound::file`), or, when the server's name is not a valid folder name on every system (`aux.example.org`, `example.com.`), at `online/_<server>/<path>`, which a server name never starts with and only the changed copy links to. The tools write only into the work folder: the download builds `<name>.<n>.mdd` (named as it would go beside the dictionary, `sounds_file`) in `<work folder>/<name>-sounds/`, and `downloaded_sounds` finds it there, or beside the dictionary when the user has put it there. **Write changed copy** (`write_changed_copy`) extracts the `.mdx` into that folder, points every online sound address the sounds `.mdd` has at its file (`local_links`: `sound://online/…` for `sound://` links and `<a href>`, `online/…` elsewhere, such as `<audio src>` or a script), leaves headwords and other addresses alone, builds `<name>.mdx` there, next to the sounds file, with the original's settings (`archive_tools::build_project`) and deletes the extracted text. Addresses that sound buttons' scripts build when pressed cannot be changed this way.

### Settings and storage

- Desktop: settings are in `mdict-data/settings.json` beside the executable (beside the AppImage file for the AppImage). If that folder cannot be written, as after an MSI install to Program Files, the app uses the user's app data folder (`app_data_dir`). A `settings.json` that cannot be read is renamed to `settings.json.bad` and the app starts with defaults.
- The embedded browser's cache is in `mdict-data/webview` on Windows and Linux; macOS uses an in-memory profile.
- An `M Dict` folder beside the executable is opened on the first start.
- The page saves the dark or light theme in `localStorage` (`mdict-theme`), and `src/theme.js` applies it before the page draws, so the window does not flash light.
- Settings → About (`about.rs`): `app_version` gives the version, and `open_project_page` opens the latest release (**Check for updates**, on every platform, also for unknown names), the sponsor pages (GitHub Sponsors, PayPal), or the Rust and Tauri pages with `tauri-plugin-opener` (a dependency on every platform, since phones show the links too), by name: it opens no other address. It is async: a plain command runs on the main thread, and on Android the opener's call goes to the main thread and is waited for, so it would never return. The app itself never connects anywhere for this. The badges under the version are drawn with CSS, not loaded from shields.io, so the page stays offline. On the web, `web/build.mjs` writes the version from `tauri.conf.json` into the page, and the Tauri badge reads WebAssembly.
- Windows packages list Javad Mazyar as publisher; the macOS and iOS bundles carry the creator credit in their metadata.

### Phones

- The chosen folder is read where it is (`linked_folder.rs`, and `FolderPlugin.kt` / `FolderPlugin.swift` in `src-tauri/mobile-folder`). Settings keep it in `linked` (`link`, `path` and `name`; the page shows the name). Only folders that hold an `.mdx` directly are listed, with all their files and subfolders; other folders are only searched, as deep as `MAX_SCAN_DEPTH`. Entries with names the app cannot use are skipped. A folder is registered for reading (`files::link`) only when it opens, and the choice in progress is kept in `CHOSEN` until then.
- Android: the app keeps a persistable read permission for the folder's tree URI (others are released once a library opens). `listFolder` returns each file's path, document id, size and change time; the library is loaded from `<app data>/linked/<hash of the tree URI>/<folder name>`, a path that is not on disk. `files.rs` serves listings for that path and opens each file through `openFile`, which hands over the descriptor from `openFileDescriptor` (`detachFd`); stylesheets, scripts and fonts up to 1 MB are kept after the first read (8 MB at most in all). Listings are sorted by path, so an unchanged folder is not reopened at start. A descriptor that is not a regular file (streamed from cloud storage) gives -1. A moved, renamed or removed folder, or a withdrawn permission, gives a plain message asking to choose the folder again.
- Android start: the listing is saved in `linked-listing.json`, and the library opens from it without listing the folder. The page then calls `check_linked_folder`, which lists the folder again and returns true when anything changed; the page reopens the library once. It is called even when opening from the saved listing failed (a renamed dictionary). If the folder cannot be listed then, the open library is kept and the saved listing is dropped, so the next start lists the folder and says why it cannot.
- iOS: the app keeps a bookmark of the folder and resolves it each time it opens (not again right after choosing it), so the library reads the real path. Security-scoped access to the folder in use stays open until another folder has opened (`releaseFolders`); the plugin's shared state is guarded by a serial queue. Files that are only in iCloud are downloaded first through `NSFileCoordinator`; one that cannot be downloaded is left out instead of failing the folder.
- When the folder cannot be read where it is (no persistable permission or bookmark, or the first `.mdx` is not a regular file), `choose_folder` returns `{copy, name, size}`. The page asks, then `copy_chosen_folder` copies it with `mobile_import.rs`: free space is checked first, the copy goes to `pending-folder` and is renamed to `folder-<time>`. `open_folder` saves `linked` with the other settings (`remember`; put back with `forget` if saving fails). After the library is stored, `linked_folder::clean_up` runs in the background: it forgets other listed folders, releases access to the previous folder when it changed (Android permissions, iOS security-scoped access), and deletes copies other than the one in use, including the `dictionaries` folder from older versions.
- Android: the text selection menu item and Share target are `LookupActivity.kt`; the in-app menu is `SelectionMenu.kt`. The Back gesture calls `window.mdictBack` in the page. iOS: the Share extension (`src-tauri/ios-share`) opens `mdictrt://lookup?word=…`, and a left-edge swipe calls `window.mdictBack`.
- Character Components and Dictionary Tools are desktop only. Character Components uses the same search box as the dictionary (`decompose` splits each character of the box one level into the parts it is made of, using the first split where the table lists several after `@` or `!`; characters the table marks `╳` stay as they are), with the component groups in a sidebar and the matching characters and keyboard beside it. Characters and keyboard parts no installed font has (`hasGlyph` in `app.js` draws each on a canvas and compares it with U+10FFFD), such as the table's own components in the private use area, are left out, and the summary counts the hidden results when the list is not cut short (an empty list of Unicode blocks searches nothing, as the backend would read it as all blocks). This check does not work on macOS, which draws a substitute for missing characters, so boxes can still appear there; `--cjk-font` in `styles.css` lists fonts with the rarer blocks.

### App size

- Release builds are optimised for size (`opt-level = "z"`), with thin LTO, one codegen unit, and stripped symbols. The crates that unpack blocks, decode text, and decode Speex keep `opt-level = "s"`, so lookups stay fast.
- The window icon is the first PNG in `bundle.icon`, embedded as raw pixels outside Windows, so it is the 256 px `icons/icon-256.png` (taken from `icon.ico`), not the 512 px `icon.png`.
- The Character Components table is stored brotli-compressed; Tauri already ships brotli's decoder for the page files. It is unpacked only when the tab is first opened.
- The web reader is run through `wasm-opt -Oz` by `web/build.mjs`.

## Project layout

| Path | Contents |
| --- | --- |
| `src/` | The app page: `dictionary.js` for the dictionary, `app.js` for Character Components, `archive-tools.js` for Dictionary Tools, `theme.js` to apply the saved theme early |
| `src-tauri/src/lib.rs` | App startup and the commands the page calls |
| `src-tauri/src/about.rs` | The version, and the release and sponsor links in Settings |
| `src-tauri/src/library.rs`, `mdict.rs`, `mdict/` | Opening dictionaries, word lookup, suggestions, and the MDict file reader |
| `src-tauri/src/archive_tools.rs`, `online_sounds.rs`, `smaller_sounds.rs` | Dictionary Tools: extracting, building, and repairing archives, downloading online pronunciations, and making sounds smaller |
| `src-tauri/src/protocol.rs` | Serves definitions and dictionary files to the entry frames |
| `src-tauri/src/search_key.rs`, `resources/traditional-simplified.txt` | Search keys: ignoring punctuation, accents and Traditional/Simplified Chinese |
| `src-tauri/src/settings.rs` | Saved settings: the library, dictionary order, and appearance |
| `src-tauri/src/files.rs` | File access for the library, and reading an Android folder through document access |
| `src-tauri/src/linked_folder.rs`, `mobile_import.rs` | Phones: reading the chosen folder where it is, and the copy for folders that cannot be read that way |
| `src-tauri/src/entry-frame.html` | The frame each definition is shown in |
| `src-tauri/src/sound-finder.js` | Dictionary Tools: the page that runs a dictionary's sound buttons offline to learn the addresses their script builds |
| `src-tauri/resources/` | Character Components data; `build.rs` compresses the large `dt.json` into the app with brotli |
| `src-tauri/mobile-folder/` | Android and iOS code: folder picker and folder access, text selection menu, and Back handling |
| `src-tauri/ios-share/` | The iOS Share extension and the script that adds it to the Xcode project |
| `web/` | The web version: WebAssembly reader, browser backend, and site build script |
| `dev/TOOLS.md` | User guide for the desktop's Dictionary Tools and Character Components tabs, linked from the README |
| `dev/tests/` | Browser tests and the README screenshot script |
| `docs/` | GitHub Pages redirect page and the README screenshots |
| `.github/workflows/release.yml` | Build/Release: tests, README screenshots, platform builds, and releases |
