//! Files that come into the app from elsewhere on the iPad: picked with the document picker, or shared to Alcyo
//! from another app (the share sheet's "Alcyo", or "Open in…", which Info.plist's document types offer for
//! recordings, PDFs and images).
//!
//! Either way iOS hands over a copy it may take back: the picker's lies in `tmp/<bundle>-Inbox`, which the system
//! empties when it needs space (an iPad with a gigabyte free empties it soon), and a shared file in
//! `Documents/Inbox`. An import that opened its file later (after the form, or behind another import) found it
//! gone: "No such file or directory". So a file is brought into the app's own folder as it arrives, moved when it
//! is already in the app's container and copied otherwise (inside a security-scoped access when the URL is one),
//! and imported from there. Once its import is over, the copy goes.
//!
//! A desktop opens files where they are, which nothing takes away: they are left there.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Where incoming files are kept until imported: `<data>/incoming`, set at start.
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Files shared to the app, brought in, waiting for the window to import them; or why one could not be.
static ARRIVED: Mutex<Vec<Result<PathBuf, String>>> = Mutex::new(Vec::new());

/// Room left beside a copy, so bringing a file in never fills the disk.
const MARGIN: u64 = 64 << 20;

/// Set where incoming files are kept, and clear what an earlier run left there: imports do not outlive the app.
pub fn start(dir: PathBuf) {
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        }
    }
    *DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

fn dir() -> Option<PathBuf> {
    DIR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Why a file could not be brought in.
#[derive(Debug, PartialEq)]
pub enum Problem {
    /// Not enough free space for the copy: how many bytes it needs.
    NoSpace { name: String, needed: u64 },
    Failed { name: String, error: String },
}

impl Problem {
    /// As the window says it.
    pub fn said(&self) -> String {
        match self {
            Problem::NoSpace { name, needed } => crate::ta!("incoming-no-space", name = name.clone(), size = crate::storage::human(*needed)),
            Problem::Failed { name, error } => crate::ta!("incoming-failed", name = name.clone(), error = error.clone()),
        }
    }
}

/// A file URL as a path: `file:///private/var/…/Inbox/2026%E5%B9%B4…%20(1).mp3` read back to its own characters.
/// Anything but a local file is not one.
pub fn path_of_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    // A host may stand before the path ("file://localhost/…"); a local file has none.
    let path = match rest.find('/') {
        Some(0) => rest,
        Some(i) if &rest[..i] == "localhost" => &rest[i..],
        _ => return None,
    };
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let mut bytes = Vec::with_capacity(path.len());
    let raw = path.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        match raw[i] {
            b'%' if i + 2 < raw.len() => match (hex(raw[i + 1]), hex(raw[i + 2])) {
                (Some(a), Some(b)) => {
                    bytes.push(a << 4 | b);
                    i += 3;
                    continue;
                }
                _ => bytes.push(b'%'),
            },
            b => bytes.push(b),
        }
        i += 1;
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(PathBuf::from(text))
}

/// Bring `src` into a folder of its own under `dir`, keeping its name (Chinese, spaces, brackets and all): moved
/// when `movable` (a copy iOS made for the app, in its own container), copied otherwise. `free` is the space left
/// where `dir` is, when known.
pub fn adopt(src: &Path, dir: &Path, movable: bool, free: Option<u64>) -> Result<PathBuf, Problem> {
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let failed = |e: std::io::Error| Problem::Failed { name: name.clone(), error: e.to_string() };
    let size = std::fs::metadata(src).map_err(failed)?.len();
    // A folder of its own, so two files of one name never meet.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let folder = std::iter::repeat_with(|| dir.join(format!("{stamp}-{}", NEXT.fetch_add(1, Ordering::Relaxed)))).find(|f| !f.exists()).unwrap_or_else(|| dir.join("file"));
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let dest = folder.join(src.file_name().unwrap_or_else(|| std::ffi::OsStr::new("file")));
    if movable && std::fs::rename(src, &dest).is_ok() {
        return Ok(dest);
    }
    // A copy needs room; a move took none.
    if free.is_some_and(|free| size + MARGIN > free) {
        let _ = std::fs::remove_dir(&folder);
        return Err(Problem::NoSpace { name, needed: size + MARGIN });
    }
    if let Err(e) = std::fs::copy(src, &dest) {
        let _ = std::fs::remove_dir_all(&folder);
        return Err(failed(e));
    }
    if movable {
        let _ = std::fs::remove_file(src);
    }
    Ok(dest)
}

/// Whether a file handed over by iOS lies in the app's own container, where it may be moved rather than copied.
fn in_container(path: &Path) -> bool {
    if !cfg!(target_os = "ios") {
        return false;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    // The system names the container both /var/… and /private/var/….
    let plain = |p: &Path| p.strip_prefix("/private").map(Path::to_path_buf).unwrap_or_else(|_| p.to_path_buf());
    home.is_some_and(|home| plain(path).starts_with(plain(&home)))
}

/// Paths from the document picker, brought in at once on the iPad; a desktop keeps them where they are. Those that
/// could not be come back as problems, said.
pub fn adopt_picked(paths: &[PathBuf]) -> (Vec<PathBuf>, Vec<String>) {
    let Some(dir) = dir().filter(|_| cfg!(target_os = "ios")) else { return (paths.to_vec(), vec![]) };
    let free = alcyo_models::free_space(dir.ancestors().find(|d| d.exists()).unwrap_or(&dir)).ok();
    let (mut kept, mut problems) = (vec![], vec![]);
    for path in paths {
        match adopt(path, &dir, in_container(path), free) {
            Ok(path) => kept.push(path),
            Err(problem) => problems.push(problem.said()),
        }
    }
    (kept, problems)
}

/// URLs the system opened the app with (a file shared to it): each brought in now, on the main thread, while iOS
/// still holds it, and left for the window to import. Called by the platform before the window may be up.
pub fn receive(urls: Vec<String>) {
    let Some(dir) = dir() else { return };
    let free = alcyo_models::free_space(dir.ancestors().find(|d| d.exists()).unwrap_or(&dir)).ok();
    let mut arrived = vec![];
    for url in urls {
        let Some(path) = path_of_url(&url) else { continue };
        let result = with_access(&url, || adopt(&path, &dir, in_container(&path), free)).map_err(|p| p.said());
        arrived.push(result);
    }
    ARRIVED.lock().unwrap_or_else(|e| e.into_inner()).extend(arrived);
}

/// What arrived since last asked.
pub fn take() -> Vec<Result<PathBuf, String>> {
    std::mem::take(&mut *ARRIVED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// An import is over with a file: its copy goes, if it is one.
pub fn release(path: &Path) {
    let Some(dir) = dir() else { return };
    if let Some(folder) = path.parent().filter(|f| f.parent() == Some(dir.as_path())) {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// `f` inside the access a security-scoped URL needs (a file opened in place, from another app's storage): asked
/// for, and given back after. A copy in the app's own Inbox needs none, and asking changes nothing for it.
#[cfg(target_os = "ios")]
fn with_access<T>(url: &str, f: impl FnOnce() -> T) -> T {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    let (Some(strings), Some(urls), Ok(text)) = (AnyClass::get(c"NSString"), AnyClass::get(c"NSURL"), std::ffi::CString::new(url)) else { return f() };
    // SAFETY: NSString's and NSURL's class constructors with a valid C string, autoreleased objects used only here;
    // start… and stop… are paired on the same URL.
    unsafe {
        let string: *mut AnyObject = msg_send![strings, stringWithUTF8String: text.as_ptr()];
        if string.is_null() {
            return f();
        }
        let nsurl: *mut AnyObject = msg_send![urls, URLWithString: string];
        if nsurl.is_null() {
            return f();
        }
        let started: Bool = msg_send![nsurl, startAccessingSecurityScopedResource];
        let out = f();
        if started.as_bool() {
            let _: () = msg_send![nsurl, stopAccessingSecurityScopedResource];
        }
        out
    }
}

#[cfg(not(target_os = "ios"))]
fn with_access<T>(_url: &str, f: impl FnOnce() -> T) -> T {
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alcyo-incoming-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_url_reads_back_to_its_own_name() {
        let url = "file:///private/var/mobile/Containers/Data/Application/D279F268/Documents/Inbox/2026%E5%B9%B412%E6%9C%8802%E6%97%A5%2017%E7%82%B918%E5%88%86(1).mp3";
        assert_eq!(path_of_url(url), Some(PathBuf::from("/private/var/mobile/Containers/Data/Application/D279F268/Documents/Inbox/2026年12月02日 17点18分(1).mp3")));
        assert_eq!(path_of_url("file://localhost/tmp/a%20b.pdf"), Some(PathBuf::from("/tmp/a b.pdf")));
        // A stray percent stays as it is.
        assert_eq!(path_of_url("file:///tmp/100%.png"), Some(PathBuf::from("/tmp/100%.png")));
        assert_eq!(path_of_url("file:///tmp/50%25%20off.png"), Some(PathBuf::from("/tmp/50% off.png")));
        assert_eq!(path_of_url("https://example.com/a.pdf"), None);
        assert_eq!(path_of_url("alcyo://open"), None);
    }

    #[test]
    fn a_file_is_copied_in_with_its_name_or_moved() {
        let root = scratch("adopt");
        let (outside, dir) = (root.join("outside"), root.join("incoming"));
        std::fs::create_dir_all(&outside).unwrap();
        let src = outside.join("2026年12月02日 17点18分(1).mp3");
        std::fs::write(&src, b"ID3 sound").unwrap();
        let copied = adopt(&src, &dir, false, None).unwrap();
        assert_eq!(copied.file_name(), src.file_name());
        assert!(copied.starts_with(&dir) && src.is_file());
        assert_eq!(std::fs::read(&copied).unwrap(), b"ID3 sound");
        // The same name again gets a folder of its own.
        let again = adopt(&src, &dir, true, None).unwrap();
        assert_ne!(again.parent(), copied.parent());
        assert!(!src.exists() && again.is_file(), "moved");
        // Gone once its import is over, and only that one.
        release(&again);
        assert!(again.is_file(), "release only touches the folder set by start");
        start(dir.clone());
        assert!(!copied.exists() && !again.exists(), "an earlier run's files are cleared");
        std::fs::write(&src, b"ID3 sound").unwrap();
        let third = adopt(&src, &dir, false, None).unwrap();
        release(&third);
        assert!(!third.exists() && !third.parent().unwrap().exists() && dir.is_dir());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_copy_that_would_fill_the_disk_is_refused_and_a_missing_file_said() {
        let root = scratch("space");
        let src = root.join("talk.m4a");
        std::fs::write(&src, vec![0u8; 1000]).unwrap();
        let dir = root.join("incoming");
        assert_eq!(adopt(&src, &dir, false, Some(MARGIN)), Err(Problem::NoSpace { name: "talk.m4a".into(), needed: 1000 + MARGIN }));
        assert!(src.is_file());
        assert!(adopt(&src, &dir, false, Some(MARGIN + 2000)).is_ok());
        assert!(matches!(adopt(&root.join("gone.mp3"), &dir, true, None), Err(Problem::Failed { name, .. }) if name == "gone.mp3"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
