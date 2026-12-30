//! Reads dictionary folders and files. On Android, a folder chosen on the device is read where
//! it is, through Android's document access: its files are listed once and placed under a
//! path in the app's storage that does not exist on disk, and each file is opened through
//! Android when it is read. Every other path is read from the disk as usual.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "android", test))]
pub(crate) use linked::{keep_only, link, Folder, Opener};

/// Files read whole, such as a stylesheet beside a dictionary, are at most as large as one
/// record the reader accepts: 256 MB on the desktop, 64 MB on phones, which have less memory.
const MAX_READ: u64 = crate::mdict::MAX_RECORD_SIZE;

pub(crate) fn open(path: &Path) -> io::Result<File> {
    #[cfg(any(target_os = "android", test))]
    if let Some(folder) = linked::under(path) {
        return folder.open(path);
    }
    File::open(path)
}

pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    #[cfg(any(target_os = "android", test))]
    if let Some(folder) = linked::under(path) {
        return folder.read(path);
    }
    read_file(open(path)?)
}

fn read_file(file: File) -> io::Result<Vec<u8>> {
    let len = file.metadata()?.len();
    if len > MAX_READ {
        return Err(io::Error::other("the file is too large"));
    }
    // A size that cannot be allocated is an error, not a crash.
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(len as usize).map_err(|_| io::Error::other("not enough memory to read the file"))?;
    file.take(MAX_READ).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn is_file(path: &Path) -> bool {
    #[cfg(any(target_os = "android", test))]
    if let Some(folder) = linked::under(path) {
        return folder.files.contains_key(path);
    }
    path.is_file()
}

/// The file at `path`, as `is_file` finds it. In a folder read through Android, a path that
/// differs only in case is found too, as an entry can link to `Style.CSS` for `style.css`
/// and the listing is matched exactly otherwise; the file's real path is returned.
pub(crate) fn find_file(path: &Path) -> Option<PathBuf> {
    #[cfg(any(target_os = "android", test))]
    if let Some(folder) = linked::under(path) {
        if folder.files.contains_key(path) {
            return Some(path.to_path_buf());
        }
        return folder.by_lowercase.get(&path.to_string_lossy().to_lowercase()).cloned();
    }
    path.is_file().then(|| path.to_path_buf())
}

/// Whether `name` can be a file or folder name on every system: not empty, no characters
/// Windows refuses (such as `:`, which also names an NTFS stream, as in `x.mdx::$DATA`), no
/// trailing dot or space (which Windows drops, so `x.mdx.` opens `x.mdx`), and no device
/// name such as `CON`.
pub(crate) fn valid_component(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(suffix, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            })
        });
    !device && !name.is_empty() && !name.ends_with(['.', ' '])
        && !name.chars().any(|ch| ch.is_control() || "<>:\"/\\|?*".contains(ch))
}

pub(crate) fn is_dir(path: &Path) -> bool {
    #[cfg(any(target_os = "android", test))]
    if let Some(folder) = linked::under(path) {
        return folder.dirs.contains_key(path);
    }
    path.is_dir()
}

/// The files and folders in `dir`, each with whether it is a folder.
pub(crate) fn children(dir: &Path) -> Vec<(PathBuf, bool)> {
    #[cfg(any(target_os = "android", test))]
    if let Some(folder) = linked::under(dir) {
        let children = folder.dirs.get(dir).map(Vec::as_slice).unwrap_or_default();
        return children.iter().map(|path| (path.clone(), folder.dirs.contains_key(path))).collect();
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|entry| {
        let path = entry.path();
        // The listing knows the type, except for a link, which is followed.
        let is_dir = match entry.file_type() {
            Ok(kind) if !kind.is_symlink() => kind.is_dir(),
            _ => path.is_dir(),
        };
        (path, is_dir)
    }).collect()
}

#[cfg(any(target_os = "android", test))]
mod linked {
    use std::collections::{HashMap, HashSet};
    use std::fs::File;
    use std::io;
    use std::path::{Component, Path, PathBuf};
    use std::sync::{Arc, Mutex, RwLock};

    /// Stylesheets, scripts and fonts up to this size are kept after the first read, so each
    /// page does not ask Android for them again. Pictures and sounds are not kept.
    const CACHED_SIZE: usize = 1024 * 1024;
    /// The most all kept files may take together.
    const CACHE_LIMIT: usize = 8 * 1024 * 1024;
    const CACHED_TYPES: [&str; 6] = ["css", "js", "woff", "woff2", "ttf", "otf"];

    #[derive(Default)]
    struct Kept {
        files: HashMap<PathBuf, Vec<u8>>,
        size: usize,
    }

    /// Opens a file of the folder by its document id.
    pub(crate) type Opener = Box<dyn Fn(&str) -> io::Result<File> + Send + Sync>;

    pub(crate) struct Folder {
        root: PathBuf,
        /// Each file's document id.
        pub(super) files: HashMap<PathBuf, String>,
        /// Each folder's files and folders.
        pub(super) dirs: HashMap<PathBuf, Vec<PathBuf>>,
        /// Each file by its path in lowercase, for links that differ in case (`find_file`).
        /// The first file listed wins when two differ only in case.
        pub(super) by_lowercase: HashMap<String, PathBuf>,
        open: Opener,
        kept: Mutex<Kept>,
    }

    /// The folders read through Android. A library that is being replaced keeps reading
    /// its own folder until the new one is ready.
    static FOLDERS: RwLock<Vec<Arc<Folder>>> = RwLock::new(Vec::new());

    impl Folder {
        /// A folder at `root` with these files: (path inside the folder, with `/` between
        /// folder names, and document id).
        pub(crate) fn new(root: PathBuf, files: impl IntoIterator<Item = (String, String)>, open: Opener) -> Self {
            let mut folder = Self {
                root: root.clone(),
                files: HashMap::new(),
                dirs: HashMap::new(),
                by_lowercase: HashMap::new(),
                open,
                kept: Mutex::default(),
            };
            folder.dirs.insert(root.clone(), Vec::new());
            let mut listed = HashSet::new();
            for (relative, id) in files {
                let relative = Path::new(&relative);
                if relative.as_os_str().is_empty()
                    || !relative.components().all(|part| matches!(part, Component::Normal(_)))
                {
                    continue;
                }
                let path = root.join(relative);
                if folder.files.contains_key(&path) || folder.dirs.contains_key(&path) {
                    continue;
                }
                folder.files.insert(path.clone(), id);
                folder.by_lowercase.entry(path.to_string_lossy().to_lowercase()).or_insert_with(|| path.clone());
                let mut child = path;
                while let Some(parent) = child.parent().map(Path::to_path_buf) {
                    if listed.insert(child.clone()) {
                        folder.dirs.entry(parent.clone()).or_default().push(child);
                    }
                    if parent == root {
                        break;
                    }
                    child = parent;
                }
            }
            folder
        }

        pub(crate) fn open(&self, path: &Path) -> io::Result<File> {
            match self.files.get(path) {
                Some(id) => (self.open)(id),
                None => Err(io::ErrorKind::NotFound.into()),
            }
        }

        pub(super) fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            let keep = path.extension().and_then(|ext| ext.to_str())
                .is_some_and(|ext| CACHED_TYPES.iter().any(|kind| ext.eq_ignore_ascii_case(kind)));
            if keep {
                if let Some(bytes) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).files.get(path) {
                    return Ok(bytes.clone());
                }
            }
            let bytes = super::read_file(self.open(path)?)?;
            if keep && bytes.len() <= CACHED_SIZE {
                let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
                if kept.size + bytes.len() <= CACHE_LIMIT && !kept.files.contains_key(path) {
                    kept.size += bytes.len();
                    kept.files.insert(path.to_path_buf(), bytes.clone());
                }
            }
            Ok(bytes)
        }

        pub(crate) fn root(&self) -> &Path {
            &self.root
        }

        /// The first dictionary in the folder, to check that it can be read where it is.
        pub(crate) fn first_dictionary(&self) -> Option<&Path> {
            let mut dictionaries: Vec<&PathBuf> = self.files.keys()
                .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mdx")))
                .collect();
            dictionaries.sort();
            dictionaries.first().map(|path| path.as_path())
        }
    }

    /// Reads `folder` through its opener from now on, in place of an earlier listing of the
    /// same folder.
    pub(crate) fn link(folder: Folder) {
        let mut folders = FOLDERS.write().unwrap_or_else(|e| e.into_inner());
        folders.retain(|old| old.root != folder.root);
        folders.push(Arc::new(folder));
    }

    /// After a library opened: forgets the folders of earlier libraries.
    pub(crate) fn keep_only(root: Option<&Path>) {
        FOLDERS.write().unwrap_or_else(|e| e.into_inner()).retain(|folder| Some(folder.root.as_path()) == root);
    }

    pub(super) fn under(path: &Path) -> Option<Arc<Folder>> {
        let folders = FOLDERS.read().unwrap_or_else(|e| e.into_inner());
        folders.iter().rev().find(|folder| path.starts_with(&folder.root)).cloned()
    }
}

/// A phone folder's place as people know it, for Settings, such as
/// "Internal storage/Download/Dictionaries", from its Android folder address (`link`) or, on
/// iOS, its path. `None` when it cannot be told; the folder's name is shown instead.
#[cfg(any(mobile, test))]
pub(crate) fn readable_folder(link: &str, path: &str) -> Option<String> {
    let place = if let Some(address) = link.strip_prefix("content://") {
        // content://<provider>/tree/<folder id>, the id percent-encoded.
        let (provider, rest) = address.split_once('/')?;
        let id = crate::protocol::percent_decode(rest.strip_prefix("tree/")?.split('/').next()?);
        match provider {
            "com.android.externalstorage.documents" => {
                let (volume, inside) = id.split_once(':')?;
                let volume = match volume {
                    "primary" => "Internal storage",
                    "home" => "Documents",
                    _ => "SD card",
                };
                format!("{volume}/{inside}")
            }
            "com.android.providers.downloads.documents" => match id.strip_prefix("raw:") {
                Some(raw) => match raw.strip_prefix("/storage/emulated/0") {
                    Some(inside) => format!("Internal storage{inside}"),
                    None => raw.to_string(),
                },
                None if id == "downloads" => "Download".into(),
                None => return None,
            },
            _ => return None,
        }
    } else {
        // iOS: iCloud Drive is told by its path. Other places (On My iPhone, and apps such as
        // cloud storage) all keep their files in an app group of their own, which the path
        // does not name, so their folders show their name.
        let (_, inside) = path.split_once("/Mobile Documents/com~apple~CloudDocs")?;
        format!("iCloud Drive{inside}")
    };
    Some(place.trim_end_matches(['/', ':']).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_where_a_phone_folder_is() {
        let android = |id: &str| readable_folder(&format!("content://com.android.externalstorage.documents/tree/{id}"), "");
        assert_eq!(android("primary%3ADownload%2FDictionaries").as_deref(), Some("Internal storage/Download/Dictionaries"));
        assert_eq!(android("primary%3A").as_deref(), Some("Internal storage"));
        assert_eq!(android("1A2B-3C4D%3AWords").as_deref(), Some("SD card/Words"));
        let downloads = "content://com.android.providers.downloads.documents/tree/raw%3A%2Fstorage%2Femulated%2F0%2FDownload%2FWords";
        assert_eq!(readable_folder(downloads, "").as_deref(), Some("Internal storage/Download/Words"));
        assert_eq!(readable_folder("content://com.example.cloud/tree/abc", ""), None);
        let icloud = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/Words";
        assert_eq!(readable_folder("bookmark", icloud).as_deref(), Some("iCloud Drive/Words"));
        let phone = "/private/var/mobile/Containers/Shared/AppGroup/X/File Provider Storage/Words";
        assert_eq!(readable_folder("bookmark", phone), None);
        assert_eq!(readable_folder("bookmark", ""), None);
    }
    use std::sync::Arc;

    #[test]
    fn a_linked_folder_is_read_through_its_opener() {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let disk = std::env::temp_dir().join(format!("mdict-linked-{}-{id}", std::process::id()));
        std::fs::create_dir_all(disk.join("English")).unwrap();
        use crate::mdict::test_writer::{build, Options};
        let mdx = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title: "Fruits" };
        let mdd = Options { utf16: true, ..mdx };
        // The test writer puts the keys in two blocks, so each file has two.
        let entries: [(&str, &[u8]); 2] = [("apple", b"<b>apple</b>"), ("pear", b"<b>pear</b>")];
        let resources: [(&str, &[u8]); 2] = [(r"\a.png", b"image"), (r"\b.png", b"image")];
        std::fs::write(disk.join("English/Fruits.mdx"), build(&entries, &mdx)).unwrap();
        std::fs::write(disk.join("English/Fruits.mdd"), build(&resources, &mdd)).unwrap();
        std::fs::write(disk.join("English/Fruits.css"), b".a {}").unwrap();

        // The folder exists only as a listing; its files are opened by id, here from `disk`.
        let root = disk.join("linked/Dictionaries");
        let files = ["English/Fruits.mdx", "English/Fruits.mdd", "English/Fruits.css", "../outside", "/absolute"];
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = opened.clone();
        let source = disk.clone();
        let opener: Opener = Box::new(move |id| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            File::open(source.join(id))
        });
        let folder = Folder::new(root.clone(), files.iter().map(|path| (path.to_string(), path.to_string())), opener);
        assert_eq!(folder.root(), root.as_path());
        assert_eq!(folder.first_dictionary(), Some(root.join("English/Fruits.mdx").as_path()));
        link(folder);

        assert!(is_dir(&root) && is_dir(&root.join("English")));
        assert!(is_file(&root.join("English/Fruits.css")) && !is_file(&root.join("English")));
        assert!(!is_file(&root.join("outside")) && !root.exists());
        assert_eq!(find_file(&root.join("english/FRUITS.CSS")), Some(root.join("English/Fruits.css")));
        assert_eq!(find_file(&root.join("English/Missing.css")), None);
        assert_eq!(children(&root), vec![(root.join("English"), true)]);
        assert_eq!(children(&root.join("English")).len(), 3);
        assert_eq!(read(&root.join("English/Fruits.css")).unwrap(), b".a {}");
        let opens = opened.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(read(&root.join("English/Fruits.css")).unwrap(), b".a {}");
        assert_eq!(opened.load(std::sync::atomic::Ordering::SeqCst), opens, "kept after the first read");
        assert!(open(&root.join("English/Missing.css")).is_err());

        let library = crate::library::Library::load(&root, Default::default()).unwrap();
        let info = library.info();
        assert_eq!(info.dictionaries.len(), 1);
        assert_eq!(info.dictionaries[0].resource_files, 1);
        assert!(opened.load(std::sync::atomic::Ordering::SeqCst) >= 2);
        drop(library);
        // Once another library opens, this folder is no longer read through its opener.
        keep_only(None);
        assert!(!is_dir(&root));
        std::fs::remove_dir_all(disk).unwrap();
    }
}
