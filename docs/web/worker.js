import init, { Archive, decodeSpeex } from "./wasm/mdict_web_reader.js";

let ready;
const normalize = value => value.trim().toLowerCase();
const order = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const relativePath = file => file.webkitRelativePath.split("/").slice(1).join("/") || file.name;
let dictionaries = [];
let assetFiles = new Map();

function lowerBound(index, key) {
  let left = 0;
  let right = index.length;
  while (left < right) {
    const middle = (left + right) >>> 1;
    if (index[middle].key < key) left = middle + 1;
    else right = middle;
  }
  return left;
}

function openLibrary(files) {
  const byFolder = new Map();
  const nextAssets = new Map();
  const mdx = [];
  const errors = [];
  for (const file of files) {
    const path = relativePath(file);
    const folder = path.slice(0, path.lastIndexOf("/") + 1);
    if (!byFolder.has(folder)) byFolder.set(folder, new Map());
    byFolder.get(folder).set(file.name.toLowerCase(), file);
    nextAssets.set(path.toLowerCase(), file);
    if (/\.mdx$/i.test(file.name)) mdx.push({ file, path, folder });
  }

  const loaded = [];
  for (const { file, path, folder } of mdx.sort((a, b) => order(a.path, b.path))) {
    let archive;
    try {
      archive = new Archive(file, false);
      const keys = JSON.parse(archive.keys());
      const title = archive.attribute("Title")?.trim();
      loaded.push({
        id: loaded.length,
        title: title && !title.includes("Title (No HTML code allowed)") ? title : file.name.slice(0, -4),
        file: path,
        folder,
        archive,
        index: keys.map((word, id) => ({ word, id, key: normalize(word) }))
          .filter(entry => entry.key)
          .sort((a, b) => order(a.key, b.key) || a.id - b.id),
        entries: keys.length,
        sidecars: byFolder.get(folder),
        companions: [],
        resources: new Map(),
      });
    } catch (error) {
      archive?.free();
      errors.push(`${path}: ${error}`);
      continue;
    }
    const dictionary = loaded.at(-1);
    const stem = file.name.slice(0, -4).toLowerCase();
    const mdds = [];
    for (const [name, companion] of dictionary.sidecars) {
      if (name === `${stem}.mdd`) mdds.push({ companion, position: 0 });
      else if (name.startsWith(`${stem}.`) && name.endsWith(".mdd")) {
        const part = name.slice(stem.length + 1, -4);
        if (/^\d+$/.test(part)) mdds.push({ companion, position: Number(part) + 1 });
      }
    }
    for (const { companion } of mdds.sort((a, b) => a.position - b.position)) {
      let resource;
      try {
        resource = new Archive(companion, true);
        const keys = JSON.parse(resource.keys());
        dictionary.companions.push(resource);
        keys.forEach((key, index) => {
          const name = key.replace(/^[\\/]+/, "").replaceAll("\\", "/").toLowerCase();
          if (!dictionary.resources.has(name)) dictionary.resources.set(name, { resource, index });
        });
      } catch (error) {
        resource?.free();
        errors.push(`${folder}${companion.name}: ${error}`);
      }
    }
  }

  if (!loaded.length) throw new Error(errors.join("\n") || "No .mdx files were found.");
  for (const dictionary of dictionaries) {
    dictionary.archive.free();
    dictionary.companions.forEach(resource => resource.free());
  }
  dictionaries = loaded;
  assetFiles = nextAssets;
  return {
    errors,
    dictionaries: loaded.map(({ id, title, file, entries, companions, sidecars, resources }) => {
      const iconExtensions = ["ico", "png", "jpg", "jpeg", "svg", "webp", "gif", "bmp"];
      const filename = file.split("/").at(-1).slice(0, -4).toLowerCase();
      const icon = iconExtensions.map(ext => `${filename}.${ext}`).find(name => sidecars.has(name))
        || iconExtensions.map(ext => `icon.${ext}`).find(name => resources.has(name));
      return { id, title, file, entries, icon, resource_files: companions.length };
    }),
  };
}

function suggest(prefix, limit) {
  const key = normalize(prefix);
  const words = new Map();
  for (const { index } of dictionaries) {
    let taken = 0;
    for (let i = lowerBound(index, key); i < index.length && taken < limit; i++) {
      const entry = index[i];
      if (!entry.key.startsWith(key)) break;
      if (!words.has(entry.key)) {
        words.set(entry.key, entry.word.trim());
        taken++;
      }
    }
  }
  return [...words].sort(([a], [b]) => order(a, b)).slice(0, limit).map(([, word]) => word);
}

function definition(dictionary, word, seen = new Set(), depth = 0) {
  const key = normalize(word);
  const { archive, index } = dictionary;
  const definitions = [];
  for (let i = lowerBound(index, key); i < index.length && index[i].key === key; i++) {
    const { id } = index[i];
    if (seen.has(id)) continue;
    seen.add(id);
    const text = archive.text(id);
    const redirect = text.trimStart().match(/^@@@LINK=([^\r\n]+)/);
    if (!redirect) definitions.push(text);
    else if (depth < 8) definitions.push(...definition(dictionary, redirect[1], seen, depth + 1));
  }
  return definitions;
}

const mimeTypes = {
  css: "text/css", js: "text/javascript", png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif",
  svg: "image/svg+xml", webp: "image/webp", bmp: "image/bmp", ico: "image/x-icon", avif: "image/avif",
  mp3: "audio/mpeg", wav: "audio/wav", ogg: "audio/ogg", oga: "audio/ogg", m4a: "audio/mp4",
  mp4: "video/mp4", webm: "video/webm", opus: "audio/ogg", flac: "audio/flac",
  ttf: "font/ttf", otf: "font/otf", woff: "font/woff", woff2: "font/woff2",
};

async function readResource(id, path) {
  const dictionary = dictionaries[id];
  if (!dictionary) return null;
  const key = path.toLowerCase();
  let sidecar = dictionary.sidecars.get(key) || assetFiles.get((dictionary.folder + key).toLowerCase());
  if (!sidecar && key.endsWith(".css") && !key.includes("/")) {
    const stem = key.slice(0, -4);
    sidecar = [...dictionary.sidecars].find(([name]) =>
      name.startsWith(`${stem}.`) && /^\d{4}\.css$/.test(name.slice(stem.length + 1))
    )?.[1];
  }
  const mdd = dictionary.resources.get(key);
  let bytes = sidecar || (mdd && mdd.resource.resource(mdd.index));
  if (!bytes) return null;
  const extension = key.split(".").at(-1);
  if (extension === "spx") {
    if (bytes instanceof Blob) bytes = new Uint8Array(await bytes.arrayBuffer());
    return new Blob([decodeSpeex(bytes)], { type: "audio/wav" });
  }
  return new Blob([bytes], { type: mimeTypes[extension] || "application/octet-stream" });
}

const commands = {
  open: openLibrary,
  suggest,
  lookup: word => {
    const key = normalize(word);
    return dictionaries.filter(({ index }) => index[lowerBound(index, key)]?.key === key)
      .map(({ id, title }) => ({ dict_id: id, title }));
  },
  page: (id, word) => {
    const dictionary = dictionaries[id];
    if (!dictionary) return "";
    if (word === null) return dictionary.archive.attribute("Description")?.trim()
      || `<p>${dictionary.entries} entries · ${dictionary.companions.length} resource files</p>`;
    return definition(dictionary, word).join('<hr class="dt-entry-separator">');
  },
  resource: readResource,
};

self.onmessage = async ({ data: { id, command, args } }) => {
  try {
    await (ready ||= init());
    const result = await commands[command](...args);
    self.postMessage({ id, result });
  } catch (error) {
    self.postMessage({ id, error: String(error) });
  }
};
