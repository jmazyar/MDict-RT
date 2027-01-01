(() => {
  const invoke = window.__TAURI__.core.invoke;
  const create = document.getElementById("archive-create");
  const extract = document.getElementById("archive-extract");
  const editor = create.elements;
  const encoding = document.getElementById("archive-encoding");
  const projectPath = document.getElementById("archive-project-path");
  const projectNotes = document.getElementById("archive-project-notes");
  const advanced = create.querySelector("details");

  advanced.addEventListener("invalid", () => { advanced.open = true; }, true);

  // Online content: shown only for a dictionary that uses websites. Pronunciations can be
  // downloaded; for other addresses a fix is suggested.
  const online = document.getElementById("online-content");
  const sounds = document.getElementById("online-sounds");
  const links = document.getElementById("online-links");
  const linksList = document.getElementById("online-links-list");
  const soundsSummary = document.getElementById("online-sounds-summary");
  const soundsProgress = document.getElementById("online-sounds-progress");
  const soundsStatus = document.getElementById("online-sounds-status");
  const soundsDownload = document.getElementById("online-sounds-download");
  const soundsCancel = document.getElementById("online-sounds-cancel");
  // A copy of the dictionary whose sound links point to the downloaded sounds, for any MDict app.
  const soundsCopy = document.getElementById("online-sounds-copy");
  const soundsWriteCopy = document.getElementById("online-sounds-write-copy");
  const soundsCopyStatus = document.getElementById("online-sounds-copy-status");
  let soundsSource = "";
  // Only the newest scan counts: a changed work folder scans the same dictionary again.
  let scanRequest = 0;
  // Sound buttons whose script builds the address: a changed copy cannot change those.
  let scriptButtons = 0;
  let downloading = false;
  // Set by Cancel while the sound finder runs, before the download itself starts.
  let findingCancelled = false;
  // Stops the sound finder while it runs.
  let stopFinding = null;

  function setSoundsStatus(message, error = false) {
    soundsStatus.textContent = message;
    soundsStatus.classList.toggle("error", error);
  }

  function setCopyStatus(message, error = false) {
    soundsCopyStatus.textContent = message;
    soundsCopyStatus.classList.toggle("error", error);
  }

  function resetCopy(downloaded) {
    soundsCopy.hidden = !downloaded;
    setCopyStatus("");
  }

  const ADD_FILES = "save the files in the dictionary's .mdd: extract the dictionary and its .mdd, put the files in the " +
    "resource folder, replace the web addresses in the source text with the file names, and build both again.";
  const LINK_KINDS = {
    page: ["Links to web pages", "Nothing to fix: the rest of the entry works."],
    picture: ["Pictures", `They do not show. To fix, ${ADD_FILES}`],
    style: ["Stylesheets", `Entries may look plain. To fix, ${ADD_FILES}`],
    script: ["Scripts", `Buttons that need them may not work. To fix, ${ADD_FILES}`],
    file: ["Fonts, pictures, or other files", `They do not load. To fix, ${ADD_FILES}`],
  };

  function showLinks(found) {
    const explained = new Set();
    linksList.replaceChildren(...found.map(({ kind, server, entries, example }) => {
      const [label, fix] = LINK_KINDS[kind] ?? LINK_KINDS.file;
      const item = document.createElement("li");
      item.append(`${label} on ${server}: ${entries.toLocaleString()} entr${entries === 1 ? "y" : "ies"}, such as “${example}”.`);
      // Each kind's fix is given once.
      if (!explained.has(fix)) {
        explained.add(fix);
        const hint = document.createElement("small");
        hint.textContent = fix;
        item.append(hint);
      }
      return item;
    }));
    links.hidden = !found.length;
  }

  async function checkOnlineSounds(source) {
    soundsSource = source;
    const request = ++scanRequest;
    online.hidden = sounds.hidden = links.hidden = true;
    setSoundsStatus("");
    resetCopy(false);
    const checking = "Checking the dictionary for online content…";
    const clearChecking = () => {
      if (extract.querySelector("[role=status]")?.textContent === checking) showStatus(extract, "");
    };
    // An earlier check still running leaves its message to this one, which may not scan at all.
    clearChecking();
    if (!/\.mdx$/i.test(source)) return;
    showStatus(extract, checking);
    let scan;
    try {
      scan = await invoke("scan_online_sounds", { source, destination: extract.elements.destination.value || null });
    } catch {
      return;
    } finally {
      if (request === scanRequest) clearChecking();
    }
    if (request !== scanRequest) return;
    showLinks(scan.links);
    online.hidden = !scan.sounds && !scan.buttons && !scan.links.length;
    if (!scan.sounds && !scan.buttons) return;
    const servers = [...new Set([...scan.servers.map(([server]) => server), ...scan.script_servers])].join(", ");
    const count = (number, one, many) => `${number.toLocaleString()} ${number === 1 ? one : many}`;
    const what = [
      scan.sounds ? count(scan.sounds, "pronunciation", "pronunciations") : "",
      scan.buttons ? count(scan.buttons, "sound button whose script", "sound buttons whose script") : "",
    ].filter(Boolean).join(" and ");
    soundsSummary.textContent =
      `This dictionary has ${what} that play${scan.sounds + scan.buttons === 1 ? "s" : ""} from ${servers}. ` +
      "Download them once to hear them offline: they are saved as an extra .mdd file in the work folder, to put next to the dictionary. " +
      "Downloading connects to that website. For personal use only.";
    scriptButtons = scan.buttons;
    if (scan.downloaded) {
      setSoundsStatus(`Already downloaded to ${scan.downloaded}. Download again to add any that are missing.`);
    }
    resetCopy(Boolean(scan.downloaded));
    sounds.hidden = false;
  }

  soundsDownload.addEventListener("click", async () => {
    const destination = extract.elements.destination.value;
    if (!destination) {
      setSoundsStatus("Choose a work folder first: the sounds are collected there before the .mdd is made.", true);
      return;
    }
    const channel = new window.__TAURI__.core.Channel();
    channel.onmessage = ({ done, total, failed, building }) => {
      soundsProgress.max = total;
      soundsProgress.value = done;
      setSoundsStatus(building
        ? "Making the .mdd file…"
        : `${done.toLocaleString()} of ${total.toLocaleString()} sounds` + (failed ? ` (${failed.toLocaleString()} failed)` : ""));
    };
    downloading = true;
    soundsDownload.disabled = soundsWriteCopy.disabled = true;
    resetCopy(false);
    soundsCancel.hidden = false;
    soundsProgress.hidden = false;
    soundsProgress.removeAttribute("value");
    setSoundsStatus("Finding the sounds…");
    findingCancelled = false;
    let unchecked = "";
    try {
      // Sound buttons whose script builds the address: the dictionary's own scripts are run
      // in the sound finder, which cannot connect anywhere, to learn the addresses.
      const buttons = await invoke("prepare_sound_finder", { source: soundsSource });
      let found = [];
      if (buttons.length && !findingCancelled) {
        // Without them, the sounds written in the entries are still downloaded.
        try { found = await findSounds(buttons); } catch (error) { unchecked = error instanceof Error ? error.message : String(error); }
      }
      if (findingCancelled) throw new Error("Cancelled.");
      soundsProgress.removeAttribute("value");
      const result = await invoke("download_online_sounds", { source: soundsSource, destination, found, progress: channel });
      const notes = [];
      if (unchecked) notes.push(`the sound buttons were left out: ${unchecked.replace(/\.$/, "")}`);
      if (result.missing) notes.push(`${result.missing.toLocaleString()} are no longer on the server (listed in missing.txt in the work folder)`);
      if (result.renamed) notes.push(`${result.renamed.toLocaleString()} play only from a changed copy of the dictionary, as their web address cannot be a file name`);
      if (result.failed) notes.push(`${result.failed.toLocaleString()} could not be downloaded now; download again to retry them`);
      setSoundsStatus(`${result.saved.toLocaleString()} sounds saved to ${result.path}.` +
        (notes.length ? ` ${notes.join("; ")}.` : "") +
        " To hear them in MDict-RT, put this file next to the dictionary.");
      resetCopy(true);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setSoundsStatus(unchecked ? `${message} The sound buttons were left out: ${unchecked}` : message, true);
    } finally {
      downloading = false;
      soundsDownload.disabled = soundsWriteCopy.disabled = false;
      // A file chosen meanwhile is checked now.
      if (extract.elements.source.value !== soundsSource) checkOnlineSounds(extract.elements.source.value);
      soundsCancel.hidden = true;
      soundsProgress.hidden = true;
    }
  });

  soundsWriteCopy.addEventListener("click", async () => {
    const destination = extract.elements.destination.value;
    if (!destination) {
      setCopyStatus("Choose a work folder first: the copy is written there.", true);
      return;
    }
    const source = soundsSource;
    soundsWriteCopy.disabled = soundsDownload.disabled = true;
    setCopyStatus("Writing the changed copy…");
    try {
      const copy = await invoke("write_changed_copy", { source, destination });
      if (source !== soundsSource) return;
      const count = (number, one, many) => `${number.toLocaleString()} ${number === 1 ? one : many}`;
      const notes = [];
      if (copy.left) notes.push(`${count(copy.left, "sound address is", "sound addresses are")} not in the sounds file and stayed as ${copy.left === 1 ? "it was" : "they were"}`);
      if (scriptButtons) notes.push("sound buttons whose script builds the address still play only in MDict-RT");
      setCopyStatus(`Saved to ${copy.path}: ${count(copy.links, "sound link", "sound links")} in ` +
        `${count(copy.entries, "entry", "entries")} now point to the sounds file.` +
        (notes.length ? ` ${notes.join("; ")}.` : "") +
        " To use it in any MDict app, put it in place of the dictionary's .mdx (keep the original somewhere safe), with the sounds file next to it.");
    } catch (error) {
      setCopyStatus(error instanceof Error ? error.message : String(error), true);
    } finally {
      soundsWriteCopy.disabled = soundsDownload.disabled = false;
    }
  });

  // Make sounds smaller: shown for an .mdd with MP3 or WAV sounds.
  const smaller = document.getElementById("smaller-sounds");
  const smallerSummary = document.getElementById("smaller-sounds-summary");
  const smallerBitrate = document.getElementById("smaller-sounds-bitrate");
  const smallerProgress = document.getElementById("smaller-sounds-progress");
  const smallerStatus = document.getElementById("smaller-sounds-status");
  const smallerStart = document.getElementById("smaller-sounds-start");
  const smallerCancel = document.getElementById("smaller-sounds-cancel");
  let smallerSource = "";
  let shrinking = false;

  const fileSize = bytes => bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;
  const filename = path => path.split(/[\\/]/).pop();

  function setSmallerStatus(message, error = false) {
    smallerStatus.textContent = message;
    smallerStatus.classList.toggle("error", error);
  }

  async function checkSounds(source) {
    smallerSource = source;
    smaller.hidden = true;
    setSmallerStatus("");
    if (!/\.mdd$/i.test(source)) return;
    let count;
    try {
      count = await invoke("count_sounds", { source });
    } catch {
      return;
    }
    if (source !== smallerSource || !count.sounds) return;
    smallerSummary.textContent =
      `This file has ${count.sounds.toLocaleString()} MP3 or WAV sound${count.sounds === 1 ? "" : "s"} (${fileSize(count.bytes)} in all). ` +
      "They can be encoded again as MP3 at a lower bitrate, stereo or mono like the original, which keeps spoken words clear. " +
      "A new .mdd is made in the work folder; this file is not changed.";
    smaller.hidden = false;
  }

  smallerStart.addEventListener("click", async () => {
    const destination = extract.elements.destination.value;
    if (!destination) {
      setSmallerStatus("Choose a work folder first: the new .mdd is made there.", true);
      return;
    }
    const channel = new window.__TAURI__.core.Channel();
    channel.onmessage = ({ stage, done, total }) => {
      if (stage === "encoding") {
        smallerProgress.max = total;
        smallerProgress.value = done;
        setSmallerStatus(`${done.toLocaleString()} of ${total.toLocaleString()} sounds`);
      } else {
        smallerProgress.removeAttribute("value");
        setSmallerStatus(stage === "building" ? "Making the new .mdd file…" : "Taking the sounds out of the file…");
      }
    };
    shrinking = true;
    smallerStart.disabled = smallerBitrate.disabled = true;
    smallerCancel.hidden = false;
    smallerProgress.hidden = false;
    smallerProgress.removeAttribute("value");
    setSmallerStatus("Starting…");
    try {
      const result = await invoke("make_sounds_smaller", {
        source: smallerSource, destination, bitrate: Number(smallerBitrate.value), progress: channel,
      });
      setSmallerStatus(`Saved ${result.path}: ${fileSize(result.before)} → ${fileSize(result.after)}, ` +
        `${result.smaller.toLocaleString()} of ${result.sounds.toLocaleString()} sounds made smaller. ` +
        `To use it, close MDict-RT and replace ${filename(smallerSource)} beside the dictionary with it.`);
    } catch (error) {
      setSmallerStatus(String(error), true);
    } finally {
      shrinking = false;
      smallerStart.disabled = smallerBitrate.disabled = false;
      if (extract.elements.source.value !== smallerSource) checkSounds(extract.elements.source.value);
      smallerCancel.hidden = true;
      smallerProgress.hidden = true;
    }
  });

  smallerCancel.addEventListener("click", () => {
    setSmallerStatus("Stopping…");
    invoke("cancel_smaller_sounds").catch(() => {});
  });

  // Runs the code of each sound button in the sound finder (served at mdict://…/sound-finder
  // with the dictionary's scripts) and collects the web addresses the scripts ask for.
  function findSounds(buttons) {
    const BATCH = 500;
    return new Promise((resolve, reject) => {
      const frame = document.createElement("iframe");
      frame.hidden = true;
      frame.sandbox = "allow-scripts";
      const urls = new Set();
      let next = 0;
      let timer;
      let loads = 0;
      const finish = error => {
        clearTimeout(timer);
        removeEventListener("message", onMessage);
        stopFinding = null;
        frame.remove();
        if (error) reject(error);
        else resolve([...urls]);
      };
      stopFinding = () => finish();
      // The finder loads once: a script that opens another page there is stopped.
      frame.addEventListener("load", () => {
        if (++loads > 1) finish(new Error("The dictionary's script tried to open a page."));
      });
      const wait = message => {
        clearTimeout(timer);
        timer = setTimeout(() => finish(new Error(message)), 30000);
      };
      const send = () => {
        if (findingCancelled || next >= buttons.length) return finish();
        soundsProgress.max = buttons.length;
        soundsProgress.value = next;
        setSoundsStatus(`Finding the sounds: ${next.toLocaleString()} of ${buttons.length.toLocaleString()} sound buttons`);
        const batch = buttons.slice(next, next + BATCH);
        frame.contentWindow.postMessage({ batch: next, buttons: batch }, "*");
        next += batch.length;
        wait("The dictionary's script stopped answering while finding the sounds.");
      };
      const onMessage = event => {
        if (event.source !== frame.contentWindow) return;
        if (event.data?.finderReady) send();
        else if (Array.isArray(event.data?.urls)) {
          for (const url of event.data.urls) urls.add(url);
          send();
        }
      };
      addEventListener("message", onMessage);
      wait("The dictionary's scripts could not be loaded to find the sounds.");
      frame.src = window.__TAURI__.core.convertFileSrc("sound-finder", "mdict");
      document.body.append(frame);
    });
  }

  soundsCancel.addEventListener("click", () => {
    findingCancelled = true;
    stopFinding?.();
    setSoundsStatus("Stopping…");
    invoke("cancel_online_sounds").catch(() => {});
  });

  function showStatus(form, message, error = false) {
    const status = form.querySelector("[role=status]");
    status.textContent = message;
    status.classList.toggle("error", error);
  }

  function updateFormat() {
    const mdd = editor.format.value === "mdd";
    document.getElementById("archive-source-label").textContent =
      mdd ? "Resource folder" : "MDX source text (.txt)";
    encoding.hidden = mdd;
    editor.encoding.disabled = mdd;
  }

  function setOptions(options) {
    const headers = { ...options.headers };
    editor.encoding.value = options.utf16 ? "utf16" : "utf8";
    editor.compression.value = options.compression;
    editor.key_compression.value = options.key_compression || "";
    editor.key_block_kib.value = options.key_block_kib;
    editor.record_block_kib.value = options.record_block_kib;
    editor.encrypt_index.checked = options.encrypt_index;
    editor.case_sensitive.checked = headers.KeyCaseSensitive?.toLowerCase() === "yes";
    editor.strip_key.checked = headers.StripKey?.toLowerCase() === "yes";
    delete headers.KeyCaseSensitive;
    delete headers.StripKey;
    editor.headers.value = JSON.stringify(headers, null, 2);
  }

  function loadProject(project, destination = "") {
    editor.format.value = project.settings.format;
    updateFormat();
    editor.source.value = project.source;
    editor.destination.value = destination;
    editor.name.value = project.settings.name;
    editor.title.value = project.title;
    editor.description.value = project.description;
    editor.icon.value = project.icon || "";
    setOptions(project.settings.options);
    advanced.open = false;
    projectPath.textContent = project.directory;
    projectNotes.textContent = project.settings.notes.join("\n");
    showStatus(create, "Project opened. Review the settings and build a new archive.");
  }

  editor.format.addEventListener("change", () => {
    updateFormat();
    editor.source.value = "";
    projectPath.textContent = projectNotes.textContent = "";
    const mdd = editor.format.value === "mdd";
    setOptions({ compression: mdd ? "zlib" : "store", key_block_kib: 32, record_block_kib: mdd ? 64 : 0 });
  });

  document.getElementById("archive-open-project").addEventListener("click", async () => {
    try {
      const directory = await invoke("pick_archive_path", { kind: "folder" });
      if (directory) loadProject(await invoke("open_archive_project", { directory }));
    } catch (error) {
      showStatus(create, String(error), true);
    }
  });

  document.getElementById("archive-clear-icon").addEventListener("click", () => {
    editor.icon.value = "";
  });

  function readOptions(data) {
    const headers = JSON.parse(data.get("headers") || "{}");
    if (!headers || typeof headers !== "object" || Array.isArray(headers)
        || Object.values(headers).some(value => typeof value !== "string")) {
      throw new Error("Header attributes must be a JSON object with text values.");
    }
    return {
      compression: data.get("compression"),
      key_compression: data.get("key_compression") || null,
      key_block_kib: Number(data.get("key_block_kib")),
      record_block_kib: Number(data.get("record_block_kib")),
      utf16: data.get("encoding") === "utf16",
      encrypt_index: data.has("encrypt_index"),
      headers: {
        ...headers,
        KeyCaseSensitive: data.has("case_sensitive") ? "Yes" : "No",
        StripKey: data.has("strip_key") ? "Yes" : "No",
      },
    };
  }

  for (const form of [create, extract]) {
    for (const button of form.querySelectorAll("[data-pick]")) {
      button.addEventListener("click", async () => {
        const type = button.dataset.pick;
        const kind = type === "source" ? (editor.format.value === "mdx" ? "text" : "folder") : type;
        try {
          const path = await invoke("pick_archive_path", { kind });
          if (!path) return;
          const field = type === "folder" ? "destination" : type === "icon" ? "icon" : "source";
          form.elements[field].value = path;
          if (form === extract && field === "source" && !downloading) checkOnlineSounds(path);
          // The sounds downloaded into the work folder are looked for again.
          if (form === extract && field === "destination" && !downloading && extract.elements.source.value) {
            checkOnlineSounds(extract.elements.source.value);
          }
          if (form === extract && field === "source" && !shrinking) checkSounds(path);
        } catch (error) {
          showStatus(form, String(error), true);
        }
      });
    }

    form.addEventListener("submit", async event => {
      event.preventDefault();
      const data = new FormData(form);
      const { source, destination, format, name, title, description, icon } = Object.fromEntries(data);
      if (!source || !destination) {
        showStatus(form, "Choose the source and output folder.", true);
        return;
      }
      // A running download or shrink can still be cancelled.
      const controls = [...create.elements, ...extract.elements]
        .filter(control => !control.disabled && control !== soundsCancel && control !== smallerCancel);
      controls.forEach(control => { control.disabled = true; });
      const creating = form === create;
      showStatus(form, creating ? "Building archive…" : "Extracting archive…");
      try {
        if (creating) {
          const path = await invoke("create_archive", {
            request: { source, destination, format, name, title, description, icon: icon || null, options: readOptions(data) },
          });
          showStatus(form, `Saved to ${path}`);
        } else {
          const project = await invoke("extract_archive", { source, destination });
          // A damaged file is extracted without what could not be read; building it repairs it.
          showStatus(extract, project.damaged
            ? `Extracted to ${project.directory}. ${project.damaged} damaged ${project.damaged === 1 ? "item was" : "items were"} left out (listed in damaged.txt); build the archive to get a repaired dictionary.`
            : `Extracted to ${project.directory}`);
          loadProject(project, destination);
        }
      } catch (error) {
        showStatus(form, String(error), true);
      } finally {
        controls.forEach(control => { control.disabled = false; });
        updateFormat();
      }
    });
  }
})();
