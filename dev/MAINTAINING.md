# Maintaining MDict-RT

How to test, build, and release MDict-RT, and how the repository is laid out. For using the app, see the [README](../README.md).

- [Tests](#tests)
- [Build/Release workflow](#buildrelease-workflow)
- [Release notes with an annotated tag](#release-notes-with-an-annotated-tag)
- [GitHub Pages](#github-pages)
- [Android signing](#android-signing)
- [Building on your own computer](#building-on-your-own-computer)
- [Project layout](#project-layout)

## Tests

All tests run on GitHub, so nothing needs to be installed to test a change. Open **Actions → Build/Release → Run workflow**, choose **Build only**, keep **Run the tests** ticked, and untick the platforms. The **Tests** job runs:

- the Rust unit tests (`cargo test --manifest-path src-tauri/Cargo.toml`)
- `dev/tests/test_app.py`, which checks the app page in Chromium, Firefox, and WebKit with a stand-in for the Tauri backend
- `dev/tests/test_web.py`, which checks the web version, built from the current code, with small generated dictionaries

## Build/Release workflow

Releases are started by hand only; pushing a tag does not start a build. Open **Actions → Build/Release → Run workflow** ([release.yml](https://github.com/jmazyar/MDict-RT/actions/workflows/release.yml)). Choose a branch or tag to build, enter a tag or leave it empty, pick a mode, then tick what to run: **Run the tests**, **Update README screenshots**, and the platforms. Everything is ticked by default. To only run the tests or update the screenshots, choose **Build only** and untick every platform.

| Mode | Tag | Where to find the packages |
| --- | --- | --- |
| **Publish release** (default) | Optional: empty publishes the next patch version, starting at `v0.0.1` | A published release under **GitHub Releases** once the selected builds and uploads succeed |
| **Build only** | Optional | **Artifacts** on the workflow run |

| Option | What it does |
| --- | --- |
| **Run the tests** | The **Tests** job: Rust unit tests, a web build from the current code, and the browser tests in Chromium, Firefox, and WebKit. Always on for **Publish release**, which creates the release only when the tests and all selected builds pass. |
| **Update README screenshots** | Also runs the tests, takes the screenshots with sample dictionaries (`dev/tests/screenshots.py`), and commits them to `docs/screenshots` in your name, only when every test passes. With **Publish release**, the README pictures then show the version being published. |

The screenshots are also kept with every run that tests, as the **screenshots** artifact. Rust and Gradle build caches make repeated runs faster.

Version tags:

- With a blank tag, **Build only** uses the native app version from `src-tauri/tauri.conf.json` on the selected ref.
- With a blank tag, **Publish release** takes the newest published release and adds one to its last number, so `v0.0.1` is followed by `v0.0.2`.
- A tag such as `v0.2` sets the native package version to `0.2.0`.
- For releases, a new tag points to the commit being built, and an existing tag must already point to that commit. Published releases are protected from replacement.

Avoid pushing changes to `.github/workflows` while a release is building: GitHub then refuses to let the run create the new tag. The run says so, and you can either start it again from the latest commit or push the tag yourself and re-run the failed jobs.

For a mobile test build, select **Android** or **iOS Simulator** and **Build only**. The artifacts are ZIPs: **MDict-RT-Android-arm64** for most Android phones, **MDict-RT-Android-x86_64** for an x86-64 device or emulator. Extract the ZIP and install the APK inside. Releases attach the APKs directly.

## Release notes with an annotated tag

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

## GitHub Pages

Set **Settings → Pages → Build and deployment → Source** to **GitHub Actions**. This works on the free plan for a public repository.

The workflow deploys the site after publishing a release with **Web** selected, when the run uses the default branch or an allowed tag. **Build only** provides a downloadable web build instead. Ordinary commits leave the site as published.

If GitHub rejects a tag deployment, open **Settings → Environments → github-pages → Deployment branches and tags**. Choose **Selected branches and tags**, add a **Branch** rule for the default branch and a **Tag** rule for `v*`, then rerun the failed deployment job.

The web build writes the site to `docs/web`, which is not kept in the repository; Pages publishes `docs/` (the redirect page and the built site) from the workflow artifact. `web/build.mjs` adapts the app page for the web. If a change to `src/index.html` means one of its edits no longer applies, the build stops with an error instead of producing a broken site.

## Android signing

The workflow signs APKs with a temporary key by default, so a new build cannot update an existing install. To support updates, set the repository Actions secrets `ANDROID_KEYSTORE_BASE64` (a base64-encoded PKCS#12 keystore with the alias `mdict`) and `ANDROID_KEYSTORE_PASSWORD`, then keep using that key for every later build.

A physical iPhone build or App Store upload requires an Apple development team and signing. Google Play uploads require a signed Android release bundle.

## Building on your own computer

GitHub Actions builds every platform, so none of this is needed for a release. To build locally, install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and Tauri CLI 2.13.

Desktop, from the repository root; the packages are written to `src-tauri/target/release/bundle/`:

```bash
cargo tauri build
```

Web, with Node.js and `wasm-bindgen-cli` 0.2.130 also installed; then open `http://localhost:8080`:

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

Desktop builds use the identifier `com.dictr.mdict-rust`. Android and iOS use `com.dictr.mdictrust`. Keep these: changing them would lose the settings and the private dictionary storage of existing installs.

## Project layout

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
| `dev/tests/` | Browser tests and the README screenshot script |
| `docs/` | GitHub Pages redirect page and the README screenshots |
| `.github/workflows/release.yml` | Build/Release: tests, README screenshots, platform builds, and releases |
