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

  // Online pronunciations: shown only for a dictionary that plays sounds from a website.
  const sounds = document.getElementById("online-sounds");
  const soundsSummary = document.getElementById("online-sounds-summary");
  const soundsProgress = document.getElementById("online-sounds-progress");
  const soundsStatus = document.getElementById("online-sounds-status");
  const soundsDownload = document.getElementById("online-sounds-download");
  const soundsCancel = document.getElementById("online-sounds-cancel");
  let soundsSource = "";
  let downloading = false;

  function setSoundsStatus(message, error = false) {
    soundsStatus.textContent = message;
    soundsStatus.classList.toggle("error", error);
  }

  async function checkOnlineSounds(source) {
    soundsSource = source;
    sounds.hidden = true;
    setSoundsStatus("");
    if (!/\.mdx$/i.test(source)) return;
    const checking = "Checking the dictionary for online pronunciations…";
    showStatus(extract, checking);
    let scan;
    try {
      scan = await invoke("scan_online_sounds", { source });
    } catch {
      return;
    } finally {
      const status = extract.querySelector("[role=status]");
      if (status.textContent === checking) showStatus(extract, "");
    }
    if (source !== soundsSource || !scan.sounds) return;
    const servers = scan.servers.map(([server]) => server).join(", ");
    soundsSummary.textContent =
      `${scan.sounds.toLocaleString()} pronunciation${scan.sounds === 1 ? "" : "s"} in this dictionary play from ${servers}. ` +
      "Download them once to hear them offline: they are saved as an extra .mdd file beside the dictionary. " +
      "Downloading connects to that website. For personal use only.";
    if (scan.downloaded) {
      setSoundsStatus(`Already downloaded to ${scan.downloaded}. Download again to add any that are missing.`);
    }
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
    soundsDownload.disabled = true;
    soundsCancel.hidden = false;
    soundsProgress.hidden = false;
    soundsProgress.removeAttribute("value");
    setSoundsStatus("Finding the sounds…");
    try {
      const result = await invoke("download_online_sounds", { source: soundsSource, destination, progress: channel });
      const notes = [];
      if (result.missing) notes.push(`${result.missing.toLocaleString()} are no longer on the server (listed in missing.txt in the work folder)`);
      if (result.failed) notes.push(`${result.failed.toLocaleString()} could not be downloaded now; download again to retry them`);
      setSoundsStatus(`${result.saved.toLocaleString()} sounds saved to ${result.path}.` +
        (notes.length ? ` ${notes.join("; ")}.` : "") +
        (result.beside_dictionary ? "" : " The dictionary's folder could not be written: move this file next to the dictionary."));
      if (result.beside_dictionary) window.mdictReloadLibrary?.(soundsSource);
    } catch (error) {
      setSoundsStatus(String(error), true);
    } finally {
      downloading = false;
      soundsDownload.disabled = false;
      soundsCancel.hidden = true;
      soundsProgress.hidden = true;
    }
  });

  soundsCancel.addEventListener("click", () => {
    setSoundsStatus("Stopping…");
    invoke("cancel_online_sounds");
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
      const controls = [...create.elements, ...extract.elements].filter(control => !control.disabled);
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
