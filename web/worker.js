import init, { Archive, decodeSpeex } from "./wasm/mdict_web_reader.js";

// The reader compiles while the user picks files, not after.
let ready = init();
ready.catch(() => { ready = null; });
const normalize = value => value.trim().toLowerCase();
// A prefix keeps its spaces: the word group "in " holds "in a way", not "inch".
const prefixKey = value => value.toLowerCase();
const order = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const relativePath = file => file.webkitRelativePath.split("/").slice(1).join("/") || file.name;
let dictionaries = [];
// Ids of the dictionaries hidden in Settings: left out of lookups and the word index.
let hidden = new Set();

// The headwords of an archive, as Archive.keys gives them.
const splitKeys = text => text ? text.split("\0") : [];
// The definitions found by the last lookup, by dictionary and word.
let lastLookup = new Map();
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
      const keys = splitKeys(archive.keys());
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
        const keys = splitKeys(resource.keys());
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
  hidden = new Set();
  lastLookup = new Map();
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

// The dictionaries a word index search covers: all of them, or only the one with this id.
const searched = dictionary => dictionary == null
  ? dictionaries.filter(({ id }) => !hidden.has(id)) : dictionaries.filter(({ id }) => id === dictionary);

function suggest(prefix, limit, dictionary) {
  const key = prefixKey(prefix);
  const words = new Map();
  for (const { index } of searched(dictionary)) {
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

// Words before or after `from` in the merged index, in index order. Matches Library::browse.
function browse(from, forward, limit, dictionary) {
  const key = normalize(from);
  const words = new Map();
  for (const { index } of searched(dictionary)) {
    let taken = 0;
    let i = lowerBound(index, key);
    if (forward) while (i < index.length && index[i].key === key) i++;
    else i--;
    for (; i >= 0 && i < index.length && taken < limit; i += forward ? 1 : -1) {
      const entry = index[i];
      if (entry.key && !words.has(entry.key)) {
        words.set(entry.key, entry.word.trim());
        taken++;
      }
    }
  }
  const sorted = [...words].sort(([a], [b]) => order(a, b)).map(([, word]) => word);
  return forward ? sorted.slice(0, limit) : sorted.slice(-limit);
}

// The groups of the word index under `prefix`, with the number of different headwords in
// each: one per character that follows it. A headword equal to `prefix` is its own group.
// Matches Library::groups: the dictionaries' sorted headwords are merged, smallest first,
// so each headword is counted once without remembering the ones already seen.
function groups(prefix, dictionary) {
  const key = prefixKey(prefix);
  const inRange = range => range.at < range.index.length && range.index[range.at].key.startsWith(key);
  const word = range => range.index[range.at].key;
  // A min-heap of the dictionaries, by their next headword.
  const heap = [];
  const swap = (i, j) => ([heap[i], heap[j]] = [heap[j], heap[i]]);
  const push = range => {
    heap.push(range);
    for (let i = heap.length - 1; i > 0;) {
      const parent = (i - 1) >> 1;
      if (word(heap[parent]) <= word(heap[i])) break;
      swap(i, parent);
      i = parent;
    }
  };
  const pop = () => {
    const top = heap[0];
    const last = heap.pop();
    if (heap.length) {
      heap[0] = last;
      for (let i = 0; ;) {
        const left = 2 * i + 1;
        let least = i;
        if (left < heap.length && word(heap[left]) < word(heap[least])) least = left;
        if (left + 1 < heap.length && word(heap[left + 1]) < word(heap[least])) least = left + 1;
        if (least === i) break;
        swap(i, least);
        i = least;
      }
    }
    return top;
  };
  for (const { index } of searched(dictionary)) {
    const range = { index, at: lowerBound(index, key) };
    if (inRange(range)) push(range);
  }
  const counts = [];
  let previous = null;
  while (heap.length) {
    const range = pop();
    const headword = word(range);
    range.at++;
    if (inRange(range)) push(range);
    if (!headword || headword === previous) continue;
    previous = headword;
    const [next] = headword.slice(key.length);
    const group = next === undefined ? headword : key + next;
    const last = counts.at(-1);
    if (last?.[0] === group) last[1]++;
    else counts.push([group, 1]);
  }
  return counts;
}

// Words spelled like `word`, for a word with no entry. Matches the app's Library::similar:
// at most two missing, extra, or wrong letters or swapped neighbours (one for short words).
function similar(word, limit) {
  const query = Array.from(normalize(word));
  if (!query.length || query.length > 48) return [];
  const max = query.length <= 4 ? 1 : 2;
  const found = new Map();
  for (const { index } of searched(null)) {
    let previous = null;
    for (const entry of index) {
      if (entry.key === previous) continue;
      previous = entry.key;
      // Each character takes one or two UTF-16 units.
      if (entry.key.length + max < query.length || entry.key.length > (query.length + max) * 2) continue;
      const edits = spellingDistance(query, Array.from(entry.key), max);
      if (!edits) continue;
      const match = found.get(entry.key);
      if (match) match.count++;
      else found.set(entry.key, { edits, count: 1, word: entry.word.trim() });
    }
  }
  const otherStart = key => Number(Array.from(key)[0] !== query[0]);
  return [...found].sort(([a, x], [b, y]) =>
    x.edits - y.edits || y.count - x.count || otherStart(a) - otherStart(b) || (a < b ? -1 : a > b ? 1 : 0))
    .slice(0, limit).map(([, { word }]) => word);
}

function spellingDistance(a, b, max) {
  if (Math.abs(a.length - b.length) > max) return null;
  let before = new Array(b.length + 1).fill(0);
  let previous = Array.from({ length: b.length + 1 }, (_, j) => j);
  let row = new Array(b.length + 1);
  for (let i = 1; i <= a.length; i++) {
    row[0] = i;
    let best = i;
    for (let j = 1; j <= b.length; j++) {
      let edits = Math.min(previous[j] + 1, row[j - 1] + 1, previous[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) edits = Math.min(edits, before[j - 2] + 1);
      row[j] = edits;
      if (edits < best) best = edits;
    }
    if (best > max) return null;
    [before, previous, row] = [previous, row, before];
  }
  return previous[b.length] <= max ? previous[b.length] : null;
}

// How many @@@LINK= redirects are followed for one entry, as in the app.
const MAX_REDIRECTS = 5;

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
    else if (depth < MAX_REDIRECTS) definitions.push(...definition(dictionary, redirect[1], seen, depth + 1));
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
  browse,
  groups,
  similar,
  // As in the app, a dictionary counts only when the word has a definition there, not just a
  // headword: a redirect to a missing word, or a loop, gives "No entry" and spelling ideas.
  lookup: word => {
    const key = normalize(word);
    lastLookup = new Map();
    return searched(null).filter(dictionary => {
      if (dictionary.index[lowerBound(dictionary.index, key)]?.key !== key) return false;
      const texts = definition(dictionary, word);
      // Kept for the pages that show them next, so each entry is read once.
      if (texts.length) lastLookup.set(`${dictionary.id}\n${word}`, texts);
      return texts.length > 0;
    }).map(({ id }) => ({ dict_id: id }));
  },
  page: (id, word) => {
    const dictionary = dictionaries[id];
    if (!dictionary) return "";
    if (word === null) return dictionary.archive.attribute("Description")?.trim()
      || `<p>${dictionary.entries} entries · ${dictionary.companions.length} resource files</p>`;
    const texts = lastLookup.get(`${id}\n${word}`) ?? definition(dictionary, word);
    return texts.join('<hr class="dt-entry-separator">');
  },
  resource: readResource,
  hide: ids => { hidden = new Set(ids); },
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
