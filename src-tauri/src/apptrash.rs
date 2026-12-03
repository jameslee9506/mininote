//! The app's own trash (TREE-23): what a delete in the app takes away waits in
//! the vault, in the hidden folder `.mininote/trash`, for 30 days, and comes back
//! or goes for good from the sidebar. With the setting off, deletes go to the
//! system's trash instead (`trashcan.rs`).
//!
//! Each entry is a folder of its own, named by an id (`<ms>-<n>`: when it went
//! in). It holds the entry under its own name, and `.item.json`, which says
//! where the entry was and when it went:
//!
//! ```text
//! .mininote/trash/.gitignore                   "*": a repository leaves the trash out
//! .mininote/trash/1764770000000-0/a.md
//! .mininote/trash/1764770000000-0/.item.json   {"path":"notes/a.md","deletedAt":1764770000000}
//! ```
//!
//! The folder is hidden, so the listing, the search and the watcher pass it by
//! (TREE-01). An entry goes in and comes out with a rename, so it never leaves
//! its volume. Only ids cross IPC, never a path of the trash.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fs_ops;
use crate::trashcan::RestoreError;

/// The trash folder, from the vault root.
const FOLDER: [&str; 2] = [".mininote", "trash"];
/// What an entry's folder says of it.
const INFO: &str = ".item.json";
/// How long an entry is kept: 30 days.
const KEEP_MS: u64 = 30 * 24 * 60 * 60 * 1000;
/// An entry's folder with nothing in it this long after it was made was left
/// half-made (a crash, a failed move); a younger one may be on its way in.
const HALF_MADE_MS: u64 = 60 * 60 * 1000;

/// What `.item.json` holds.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    /// The vault path the entry had.
    path: String,
    /// When it went, in ms since the Unix epoch.
    deleted_at: u64,
}

/// `TrashItem` in src/lib/types.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub path: String,
    pub deleted_at: u64,
    /// `dir` or `file`, as `EntryKind`.
    pub kind: &'static str,
}

/// An entry's folder, read: where the entry was, when it went, and where it is.
struct Entry {
    path: String,
    deleted_at: u64,
    item: PathBuf,
}

fn now() -> u64 {
    fs_ops::now_ms().max(0.0) as u64
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// The trash folder of the vault `root`, while it is there as a real folder.
fn existing(root: &Path) -> Option<PathBuf> {
    let mut dir = root.to_path_buf();
    for part in FOLDER {
        dir.push(part);
        if !is_real_dir(&dir) {
            return None;
        }
    }
    Some(dir)
}

/// The trash folder of the vault `root`, made where it is missing: real folders,
/// never through a link, and never the root itself (VAULT-06).
fn make(root: &Path) -> io::Result<PathBuf> {
    let mut dir = root.to_path_buf();
    for part in FOLDER {
        dir.push(part);
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "something else has the trash folder's name",
                ))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => match fs::create_dir(&dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && is_real_dir(&dir) => {}
                Err(e) => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
    let ignore = dir.join(".gitignore");
    if fs::symlink_metadata(&ignore).is_err() {
        let _ = fs::write(&ignore, "*\n");
    }
    Ok(dir)
}

/// Whether `abs` is the trash folder, in it, or holds it: never an entry of it.
pub fn touches(root: &Path, abs: &Path) -> bool {
    let trash = root.join(FOLDER[0]).join(FOLDER[1]);
    abs.starts_with(&trash) || trash.starts_with(abs)
}

/// The time in an id as [`put`] makes them, `<ms>-<n>`. Anything else names no
/// entry: an id from the webview never reaches another path.
fn id_time(id: &str) -> Option<u64> {
    let (ms, n) = id.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 20 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(ms) || !digits(n) {
        return None;
    }
    ms.parse().ok()
}

/// The folder `dir` of an entry that went in at `ms`. Its item is the one named
/// as the info says, or the only one there; without info, it was at the root and
/// went at `ms`. `None` while no item is there (or several, and none named).
/// Hidden names are not items: the info, and what a file manager leaves.
fn read(dir: &Path, ms: u64) -> Option<Entry> {
    let info = fs::read(dir.join(INFO))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Info>(&bytes).ok());
    let items: Vec<OsString> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|child| child.file_name())
        .filter(|name| !fs_ops::is_hidden_name(name))
        .collect();
    let named = info
        .as_ref()
        .and_then(|info| info.path.rsplit('/').next())
        .map(OsStr::new)
        .filter(|name| items.iter().any(|item| item == name));
    let item = match (named, items.as_slice()) {
        (Some(name), _) => name.to_owned(),
        (None, [only]) => only.clone(),
        _ => return None,
    };
    let (path, deleted_at) = match info {
        Some(info) => (info.path, info.deleted_at),
        None => (item.to_str()?.to_owned(), ms),
    };
    Some(Entry {
        path,
        deleted_at,
        item: dir.join(item),
    })
}

/// Moves the entry `abs`, the vault path `rel`, into the trash: a link itself,
/// never its file. Returns its id. Fails, with nothing moved, where the entry is
/// on another volume than the trash or the vault cannot be written.
pub fn put(root: &Path, rel: &str, abs: &Path) -> io::Result<String> {
    let name = abs
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no name"))?;
    // A hidden name could be the info's, and the vault lists none (TREE-01).
    if fs_ops::is_hidden_name(name) || touches(root, abs) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not an entry the trash takes",
        ));
    }
    let trash = make(root)?;
    let at = now();
    let (id, dir) = (0..1000)
        .find_map(|n| {
            let id = format!("{at}-{n}");
            let dir = trash.join(&id);
            match fs::create_dir(&dir) {
                Ok(()) => Some(Ok((id, dir))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e)),
            }
        })
        .unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "no free id in the trash",
            ))
        })?;
    let info = serde_json::to_vec(&Info {
        path: rel.to_owned(),
        deleted_at: at,
    })
    .map_err(io::Error::other)?;
    let moved =
        fs::write(dir.join(INFO), info).and_then(|()| fs_ops::rename_retry(abs, &dir.join(name)));
    if let Err(e) = moved {
        // Nothing came in: only the info goes, and the folder only if it is empty.
        let _ = fs::remove_file(dir.join(INFO));
        let _ = fs::remove_dir(&dir);
        return Err(e);
    }
    fs_ops::sync_dir(&dir);
    Ok(id)
}

/// The entries in the trash of the vault `root`, the newest first. What is past
/// its 30 days, and what was left half-made, is deleted for good on the way.
pub fn list(root: &Path) -> io::Result<Vec<TrashItem>> {
    let Some(trash) = existing(root) else {
        return Ok(Vec::new());
    };
    let now = now();
    let mut items = Vec::new();
    for child in fs::read_dir(&trash)?.flatten() {
        let Ok(id) = child.file_name().into_string() else {
            continue;
        };
        let Some(ms) = id_time(&id) else { continue };
        let dir = child.path();
        if !is_real_dir(&dir) {
            continue;
        }
        let age = now.saturating_sub(ms);
        match read(&dir, ms) {
            Some(entry) if now.saturating_sub(entry.deleted_at) >= KEEP_MS => {
                let _ = fs::remove_dir_all(&dir);
            }
            Some(entry) => {
                let is_dir = fs::symlink_metadata(&entry.item).is_ok_and(|meta| meta.is_dir());
                items.push(TrashItem {
                    id,
                    path: entry.path,
                    deleted_at: entry.deleted_at,
                    kind: if is_dir { "dir" } else { "file" },
                });
            }
            None => {
                let empty = fs::read_dir(&dir).is_ok_and(|list| {
                    list.flatten()
                        .all(|child| fs_ops::is_hidden_name(&child.file_name()))
                });
                if (empty && age >= HALF_MADE_MS) || age >= KEEP_MS {
                    let _ = fs::remove_dir_all(&dir);
                }
            }
        }
    }
    items.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(items)
}

/// Deletes for good what is past its 30 days (`vault_open`). Best effort.
pub fn purge(root: &Path) {
    if let Err(e) = list(root) {
        log::warn!("trash: {e}");
    }
}

/// Takes the entry `id` out of the trash to `to`, a place of the vault whose
/// folders are there. `still_free` is asked again right before the entry moves:
/// nothing is ever replaced.
pub fn take_out(
    root: &Path,
    id: &str,
    to: &Path,
    still_free: &dyn Fn() -> bool,
) -> Result<(), RestoreError> {
    let ms = id_time(id).ok_or(RestoreError::Gone)?;
    let dir = existing(root).ok_or(RestoreError::Gone)?.join(id);
    if !is_real_dir(&dir) {
        return Err(RestoreError::Gone);
    }
    let entry = read(&dir, ms).ok_or(RestoreError::Gone)?;
    let free = || {
        if still_free() {
            Ok(())
        } else {
            Err(RestoreError::Taken)
        }
    };
    fs_ops::rename_guarded(&entry.item, to, &free, |e| match e.kind() {
        io::ErrorKind::NotFound => RestoreError::Gone,
        _ => RestoreError::Other(e.to_string()),
    })?;
    // What is left is the info; a folder that will not go is cleared by `list` later.
    let _ = fs::remove_file(dir.join(INFO));
    let _ = fs::remove_dir(&dir);
    Ok(())
}

/// Deletes the entry `id` for good: its item first, so that an entry that cannot
/// be deleted whole still says what it is. An entry that is gone already is no
/// failure.
pub fn delete(root: &Path, id: &str) -> io::Result<()> {
    let Some(ms) = id_time(id) else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such entry"));
    };
    let Some(trash) = existing(root) else {
        return Ok(());
    };
    let dir = trash.join(id);
    if !is_real_dir(&dir) {
        return Ok(());
    }
    if let Some(entry) = read(&dir, ms) {
        let removed = match fs::symlink_metadata(&entry.item) {
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(&entry.item),
            Ok(_) => fs::remove_file(&entry.item),
            Err(e) => Err(e),
        };
        match removed {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    match fs::remove_dir_all(&dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mininote-apptrash-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_entry_goes_in_and_comes_back() {
        let root = scratch_dir("round");
        fs::create_dir(root.join("notes")).unwrap();
        fs::write(root.join("notes/a.md"), "text").unwrap();
        let id = put(&root, "notes/a.md", &root.join("notes/a.md")).unwrap();
        assert!(!root.join("notes/a.md").exists());
        assert_eq!(
            fs::read_to_string(root.join(".mininote/trash/.gitignore")).unwrap(),
            "*\n"
        );

        let items = list(&root).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].id.as_str(), items[0].path.as_str(), items[0].kind),
            (id.as_str(), "notes/a.md", "file")
        );

        // Nothing is replaced: a taken place keeps the entry in the trash.
        let taken = take_out(&root, &id, &root.join("notes/a.md"), &|| false);
        assert!(matches!(taken, Err(RestoreError::Taken)));
        take_out(&root, &id, &root.join("notes/a 1.md"), &|| true).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("notes/a 1.md")).unwrap(),
            "text"
        );
        assert!(list(&root).unwrap().is_empty());
        assert!(!root.join(".mininote/trash").join(&id).exists());
        assert!(matches!(
            take_out(&root, &id, &root.join("b.md"), &|| true),
            Err(RestoreError::Gone)
        ));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_goes_whole_and_is_deleted_for_good() {
        let root = scratch_dir("folder");
        fs::create_dir_all(root.join("box/inner")).unwrap();
        fs::write(root.join("box/inner/x.md"), "x").unwrap();
        let id = put(&root, "box", &root.join("box")).unwrap();
        assert_eq!(list(&root).unwrap()[0].kind, "dir");
        delete(&root, &id).unwrap();
        assert!(list(&root).unwrap().is_empty());
        // Gone already, and an id that names nothing.
        delete(&root, &id).unwrap();
        assert!(delete(&root, "../x").is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn old_and_half_made_entries_are_cleared() {
        let root = scratch_dir("old");
        let trash = make(&root).unwrap();
        let now = now();
        let entry = |id: &str, deleted_at: u64, item: bool| {
            let dir = trash.join(id);
            fs::create_dir(&dir).unwrap();
            let info = serde_json::to_vec(&Info {
                path: "a.md".into(),
                deleted_at,
            })
            .unwrap();
            fs::write(dir.join(INFO), info).unwrap();
            if item {
                fs::write(dir.join("a.md"), "a").unwrap();
            }
        };
        let old = now - KEEP_MS - 1;
        let fresh = now - 1000;
        entry(&format!("{old}-0"), old, true);
        entry(&format!("{fresh}-0"), fresh, true);
        entry(
            &format!("{}-0", now - HALF_MADE_MS - 1),
            now - HALF_MADE_MS - 1,
            false,
        );
        entry(&format!("{fresh}-1"), fresh, false);
        fs::create_dir(trash.join("not-an-id")).unwrap();

        let items = list(&root).unwrap();
        assert_eq!(
            items.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
            vec![format!("{fresh}-0")]
        );
        assert!(!trash.join(format!("{old}-0")).exists());
        assert!(!trash.join(format!("{}-0", now - HALF_MADE_MS - 1)).exists());
        // One on its way in, and what is not the trash's, stay.
        assert!(trash.join(format!("{fresh}-1")).exists());
        assert!(trash.join("not-an-id").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_trash_never_takes_itself() {
        let root = scratch_dir("itself");
        make(&root).unwrap();
        assert!(put(&root, ".mininote", &root.join(".mininote")).is_err());
        assert!(put(&root, ".mininote/trash/x", &root.join(".mininote/trash/x")).is_err());
        assert!(touches(&root, &root.join(".mininote/trash/1-0/a.md")));
        assert!(!touches(&root, &root.join("notes/a.md")));
        fs::remove_dir_all(&root).unwrap();
    }
}
