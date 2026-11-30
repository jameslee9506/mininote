//! The history of a file in git (NAV-11, ARCHITECTURE §6.11), read through the git program.
//!
//! Read-only: git lists the commits that changed a file and writes its patches, and nothing
//! here changes a repository, its index or its working tree. This is the only module that
//! starts git, and it starts it only for a file with a `.git` somewhere above it.
//!
//! A patch is asked for by a commit's id alone. The paths git is given come from the file's
//! vault path, or from the history this window was given last (`Memo`): no path the webview
//! sends ever reaches git.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::WebviewWindow;

use crate::error::{AppError, AppResult, ErrorKind};
use crate::vault::{self, blocking};

/// Commits listed for one file at most; `GitHistory::truncated` says there were more.
const MAX_COMMITS: usize = 1000;
/// A patch is cut after this many bytes (`GitPatch::truncated`).
const MAX_PATCH: usize = 1 << 20;
/// The listing of `MAX_COMMITS` commits with their paths stays far below this.
const MAX_LOG: usize = 16 << 20;
const MAX_STDERR: usize = 16 << 10;
/// How long each kind of command may run before it is stopped. A `--follow` walk through a
/// big repository is the slow one.
const TRACKED_TIMEOUT: Duration = Duration::from_secs(5);
const LOG_TIMEOUT: Duration = Duration::from_secs(30);
const DIFF_TIMEOUT: Duration = Duration::from_secs(15);
/// How often a running git is checked against its deadline.
const POLL: Duration = Duration::from_millis(3);

/// Starts every commit's record in `FORMAT`.
const RS: u8 = 0x1e;
/// Four NUL-terminated fields per commit; then `\n` and the `--name-status -z` entries.
const FORMAT: &str = "--format=%x1e%H%x00%aN%x00%at%x00%s";
/// The patch options of `git show` and `git diff`: plain text, the file's own bytes (no
/// external diff, no textconv driver), three lines of context, renames paired.
const PATCH: [&str; 5] = ["--no-color", "--no-ext-diff", "--no-textconv", "-U3", "-M"];

/// Settings that would change what git writes, set back to git's defaults for every command.
const CONFIG: [&str; 10] = [
    "core.quotePath=false",
    "core.pager=cat",
    "color.ui=never",
    "i18n.logOutputEncoding=UTF-8",
    "log.showRoot=true",
    "log.showSignature=false",
    "diff.noprefix=false",
    "diff.mnemonicPrefix=false",
    "diff.relative=false",
    "diff.suppressBlankEmpty=false",
];

/// Variables that would point git at another repository than the file's.
const FOREIGN_ENV: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
];

/// One commit of a file's history. Mirrors `GitCommit` in src/lib/types.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub oid: String,
    pub author: String,
    /// When the commit was authored, in ms since the Unix epoch.
    pub time: f64,
    /// The first line of its message.
    pub subject: String,
    /// The file's path in the commit, from the repository's top folder, `/`-separated.
    pub path: String,
    /// Where a rename or a copy took the file from.
    pub old_path: Option<String>,
    /// What the commit did to the file: `A`, `M`, `D`, `R`, `C` or `T`.
    pub status: String,
}

/// Mirrors `GitHistory` in src/lib/types.ts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHistory {
    /// The newest first.
    pub commits: Vec<GitCommit>,
    /// More commits changed the file than `commits` holds.
    pub truncated: bool,
    /// The file differs from its last commit: it has changes not committed yet.
    pub changed: bool,
}

/// A unified diff as git writes it. Mirrors `GitPatch` in src/lib/types.ts.
#[derive(Debug, Serialize)]
pub struct GitPatch {
    pub text: String,
    /// The patch was cut after `MAX_PATCH` bytes, at a line's end.
    pub truncated: bool,
}

/// The history `git_history` gave a window last, kept in its `VaultState`: `git_diff` takes
/// the paths of a commit from it.
#[derive(Default)]
pub struct Memo(Option<Listed>);

struct Listed {
    epoch: u64,
    /// The file, as `vault::resolve` gave it.
    file: PathBuf,
    /// The top folder of its working tree, where git runs.
    top: PathBuf,
    /// Each commit's id, with the file's path in it and the path it came from.
    commits: Vec<(String, String, Option<String>)>,
}

impl Memo {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The top folder and the file's paths in the commit `oid`, when the last history was of
    /// `file`, under `epoch`, and listed that commit.
    fn find(&self, epoch: u64, file: &Path, oid: &str) -> Option<(PathBuf, Vec<String>)> {
        let listed = self
            .0
            .as_ref()
            .filter(|l| l.epoch == epoch && l.file == file)?;
        let (_, path, old) = listed.commits.iter().find(|(id, ..)| id == oid)?;
        let mut paths = vec![path.clone()];
        paths.extend(old.iter().cloned());
        Some((listed.top.clone(), paths))
    }
}

/// A file in a git working tree.
struct Located {
    /// The working tree's top folder: the nearest one above the file that holds a `.git`.
    top: PathBuf,
    /// The file's path from there, `/`-separated.
    path: String,
}

/// The working tree `file` is in: the nearest folder above it with a `.git` entry (a folder,
/// or the file of a linked worktree or a submodule), and the file's path from there. None
/// when there is none, or the path is not UTF-8: git is not started then.
fn locate(file: &Path) -> Option<Located> {
    let mut dir = file.parent()?;
    while dir.join(".git").symlink_metadata().is_err() {
        dir = dir.parent()?;
    }
    let mut parts = Vec::new();
    for part in file.strip_prefix(dir).ok()?.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_str()?),
            _ => return None,
        }
    }
    Some(Located {
        top: dir.to_path_buf(),
        path: parts.join("/"),
    })
}

fn not_in_repository() -> AppError {
    AppError::new(ErrorKind::NotFound, "the file is not in a git repository")
}

/// `git_tracked` (scoped): whether git tracks the file, so that it has a history to show.
/// False outside a working tree, where git is missing, and on any failure.
#[tauri::command]
pub async fn git_tracked(window: WebviewWindow, epoch: u64, path: String) -> AppResult<bool> {
    blocking(&window, move |state| {
        let root = state.check(epoch)?;
        let file = vault::resolve(&root, &path)?;
        let Some(at) = locate(&file) else {
            return Ok(false);
        };
        let listed = git(
            &at.top,
            &["ls-files", "-z"],
            &[&at.path],
            4096,
            TRACKED_TIMEOUT,
        );
        Ok(listed.is_ok_and(|run| run.code == Some(0) && !run.stdout.is_empty()))
    })
    .await
}

/// `git_history` (scoped): the commits that changed the file, the newest first and across
/// its renames, and whether it has changes not committed yet. The window keeps the list
/// for `git_diff`.
#[tauri::command]
pub async fn git_history(window: WebviewWindow, epoch: u64, path: String) -> AppResult<GitHistory> {
    blocking(&window, move |state| {
        let root = state.check(epoch)?;
        let file = vault::resolve(&root, &path)?;
        let at = locate(&file).ok_or_else(not_in_repository)?;
        let max = format!("--max-count={}", MAX_COMMITS + 1);
        let args = [
            "log",
            "-z",
            "-M",
            "--follow",
            "--no-merges",
            "--name-status",
            FORMAT,
            &max,
            "HEAD",
        ];
        let run = git(&at.top, &args, &[&at.path], MAX_LOG, LOG_TIMEOUT)?;
        let mut commits = if run.code == Some(0) && !run.cut {
            parse_log(&run.stdout, &at.path)
        } else if head_unborn(&at.top) {
            Vec::new() // a repository without commits yet: nothing to list
        } else {
            return Err(failed("git log", &run));
        };
        let truncated = commits.len() > MAX_COMMITS;
        commits.truncate(MAX_COMMITS);
        // `--quiet` exits with 1 when the file differs from HEAD, staged or not.
        let changed = git(
            &at.top,
            &["diff", "--quiet", "--no-ext-diff", "--no-textconv", "HEAD"],
            &[&at.path],
            0,
            DIFF_TIMEOUT,
        )
        .is_ok_and(|run| run.code == Some(1));
        let memo = commits
            .iter()
            .map(|c| (c.oid.clone(), c.path.clone(), c.old_path.clone()))
            .collect();
        *state.history() = Memo(Some(Listed {
            epoch,
            file,
            top: at.top,
            commits: memo,
        }));
        Ok(GitHistory {
            commits,
            truncated,
            changed,
        })
    })
    .await
}

/// `git_diff` (scoped): the file's patch in the commit `oid` of the history this window was
/// given last, or, without `oid`, its changes not committed yet (against HEAD). `not_found`
/// when that history is of another file, of another vault, or lacks the commit.
#[tauri::command]
pub async fn git_diff(
    window: WebviewWindow,
    epoch: u64,
    path: String,
    oid: Option<String>,
) -> AppResult<GitPatch> {
    blocking(&window, move |state| {
        let root = state.check(epoch)?;
        let file = vault::resolve(&root, &path)?;
        let run = match oid {
            None => {
                let at = locate(&file).ok_or_else(not_in_repository)?;
                let mut args = vec!["diff"];
                args.extend(PATCH);
                args.push("HEAD");
                git(&at.top, &args, &[&at.path], MAX_PATCH, DIFF_TIMEOUT)?
            }
            Some(oid) => {
                let found = state.history().find(epoch, &file, &oid);
                let (top, paths) = found.ok_or_else(|| {
                    AppError::new(ErrorKind::NotFound, "that commit is not in the history")
                })?;
                // A listed commit is never a merge: `show` writes its patch against its parent,
                // or against nothing for the first commit. Both paths, so a rename pairs up.
                let mut args = vec!["show", "--format=", "--no-notes"];
                args.extend(PATCH);
                args.push(&oid);
                let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
                git(&top, &args, &paths, MAX_PATCH, DIFF_TIMEOUT)?
            }
        };
        // A cut patch ended git early, whatever it exited with.
        if run.code != Some(0) && !run.cut {
            return Err(failed("git diff", &run));
        }
        Ok(patch_text(run.stdout, run.cut))
    })
    .await
}

/// The patch as text, cut at its last line's end when it was cut.
fn patch_text(mut bytes: Vec<u8>, cut: bool) -> GitPatch {
    if cut {
        let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        bytes.truncate(end);
    }
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    GitPatch {
        text,
        truncated: cut,
    }
}

/// HEAD names a branch without commits yet.
fn head_unborn(top: &Path) -> bool {
    git(
        top,
        &["rev-parse", "-q", "--verify", "HEAD"],
        &[],
        4096,
        TRACKED_TIMEOUT,
    )
    .is_ok_and(|run| run.code == Some(1))
}

fn failed(what: &str, run: &Run) -> AppError {
    let stderr = String::from_utf8_lossy(&run.stderr);
    AppError::new(ErrorKind::Io, format!("{what}: {}", stderr.trim()))
}

// ── Running git ──────────────────────────────────────────────────────────

/// What one git command did.
struct Run {
    /// Its exit status; None when a signal ended it.
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    /// Its output went past the limit, and was cut there.
    cut: bool,
}

/// Runs `git <args> -- <paths>` in the folder `top`, keeping at most `limit` bytes of its
/// output: past them the pipe closes, which ends git. Stopped after `timeout`.
///
/// Every command reads only: optional locks are off, so not even the index's cached stat
/// data is written, and nothing prompts or fetches (a partial clone fetches missing objects
/// otherwise). The paths are literal, so a name like `[a].md` is no pattern.
fn git(
    top: &Path,
    args: &[&str],
    paths: &[&str],
    limit: usize,
    timeout: Duration,
) -> AppResult<Run> {
    let program =
        program().ok_or_else(|| AppError::new(ErrorKind::NotFound, "git is not installed"))?;
    let mut cmd = Command::new(program);
    cmd.current_dir(top)
        .args(["--no-pager", "--no-optional-locks"]);
    for setting in CONFIG {
        cmd.args(["-c", setting]);
    }
    cmd.args(args).arg("--").args(paths);
    for name in FOREIGN_ENV {
        cmd.env_remove(name);
    }
    cmd.env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat");
    if let Some(path) = search_path(program) {
        cmd.env("PATH", path);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        // A console program started from a windowed app opens a console window of its own.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| AppError::from_io(e, "git"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout = thread::spawn(move || read_up_to(stdout, limit));
    let stderr = thread::spawn(move || read_up_to(stderr, MAX_STDERR));
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| AppError::from_io(e, "git"))? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::new(
                ErrorKind::Io,
                "git took too long and was stopped",
            ));
        }
        thread::sleep(POLL);
    };
    let (stdout, cut) = stdout.join().unwrap_or_default();
    let (stderr, _) = stderr.join().unwrap_or_default();
    Ok(Run {
        code: status.code(),
        stdout,
        stderr,
        cut,
    })
}

/// Reads `pipe` to its end, or to `limit` bytes; true when there was more. The pipe closes
/// on return, so a git still writing to it ends.
fn read_up_to(pipe: Option<impl Read>, limit: usize) -> (Vec<u8>, bool) {
    let mut bytes = Vec::new();
    let Some(pipe) = pipe else {
        return (bytes, false);
    };
    // One byte past the limit tells an output that was cut from one that fits exactly.
    let _ = pipe.take(limit as u64 + 1).read_to_end(&mut bytes);
    let cut = bytes.len() > limit;
    bytes.truncate(limit);
    (bytes, cut)
}

/// The git program, looked for once.
fn program() -> Option<&'static Path> {
    static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();
    PROGRAM.get_or_init(find_program).as_deref()
}

/// macOS: `/usr/bin/git` is a stub that asks to install the developer tools when they are
/// missing, so it is never started. A real git is looked for where the installers put one,
/// then in the developer folder `xcode-select` names (which asks nothing).
#[cfg(target_os = "macos")]
fn find_program() -> Option<PathBuf> {
    const KNOWN: [&str; 5] = [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/opt/local/bin/git",
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];
    if let Some(found) = KNOWN.iter().map(PathBuf::from).find(|p| p.is_file()) {
        return Some(found);
    }
    let out = Command::new("/usr/bin/xcode-select")
        .arg("-p")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let dir = String::from_utf8(out.stdout).ok()?;
    let found = Path::new(dir.trim()).join("usr/bin/git");
    found.is_file().then_some(found)
}

/// Elsewhere git is the `git` on the PATH; a missing one fails to start.
#[cfg(not(target_os = "macos"))]
fn find_program() -> Option<PathBuf> {
    Some(PathBuf::from("git"))
}

/// macOS: an app started from the Finder has a PATH without the folders Homebrew installs
/// into, where git finds the helpers it starts by name (`git-lfs` for a filter). They are
/// added, with git's own folder. Elsewhere the PATH stays as it is.
#[cfg(target_os = "macos")]
fn search_path(program: &Path) -> Option<std::ffi::OsString> {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&current).collect();
    let extra = program.parent().map(Path::to_path_buf).into_iter();
    for dir in extra.chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from)) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs).ok()
}

#[cfg(not(target_os = "macos"))]
fn search_path(_program: &Path) -> Option<std::ffi::OsString> {
    None
}

// ── The listing ──────────────────────────────────────────────────────────

/// Reads what `git log -z --name-status` writes in `FORMAT`. When a commit names several
/// changes, the one of the followed name is the file's; a rename or a copy makes its source
/// the name followed into older commits, as `--follow` does.
fn parse_log(out: &[u8], path: &str) -> Vec<GitCommit> {
    let mut commits = Vec::new();
    let mut followed = path.as_bytes().to_vec();
    let mut at = 0;
    while let Some(start) = out[at..].iter().position(|&b| b == RS) {
        at += start + 1;
        let mut fields: [&[u8]; 4] = [&[]; 4];
        for slot in &mut fields {
            match field(out, &mut at) {
                Some(value) => *slot = value,
                None => return commits,
            }
        }
        let mut changes = Vec::new();
        if out.get(at) == Some(&b'\n') {
            at += 1;
            // A status never starts with RS, so one here starts the next commit.
            while at < out.len() && out[at] != RS {
                let Some(change) = change(out, &mut at) else {
                    break;
                };
                changes.push(change);
            }
        }
        let Some(change) = changes
            .iter()
            .find(|c| c.path == followed.as_slice())
            .or(changes.first())
        else {
            continue;
        };
        if let Some(old) = change.old {
            followed = old.to_vec();
        }
        let seconds: f64 = std::str::from_utf8(fields[2])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0);
        commits.push(GitCommit {
            oid: text(fields[0]),
            author: text(fields[1]),
            time: seconds * 1000.0,
            subject: text(fields[3]),
            path: text(change.path),
            old_path: change.old.map(text),
            status: char::from(change.status).to_string(),
        });
    }
    commits
}

/// One `--name-status` entry; `old` is the source of a rename or a copy.
struct Change<'a> {
    status: u8,
    old: Option<&'a [u8]>,
    path: &'a [u8],
}

/// `<status>\0<path>\0`, or `R<score>\0<old>\0<new>\0` and `C<score>\0<old>\0<new>\0`.
fn change<'a>(out: &'a [u8], at: &mut usize) -> Option<Change<'a>> {
    let status = *field(out, at)?.first()?;
    let first = field(out, at)?;
    if matches!(status, b'R' | b'C') {
        let path = field(out, at)?;
        Some(Change {
            status,
            old: Some(first),
            path,
        })
    } else {
        Some(Change {
            status,
            old: None,
            path: first,
        })
    }
}

/// The NUL-terminated field at `at`; None when the output stops before its NUL.
fn field<'a>(out: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let rest = out.get(*at..)?;
    let end = rest.iter().position(|&b| b == 0)?;
    *at += end + 1;
    Some(&rest[..end])
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `git log -z -M --follow --no-merges --name-status` of a note with a Hangul name
    /// (git 2.48.1): an edit, a rename, an edit and the first commit, with shortened ids.
    const FOLLOW: &[u8] =
        b"\x1eaaaa\0Ann Author\x001796002622\0add three\0\nM\0notes/b \xed\x95\x9c.md\0\
        \x1ebbbb\0Ann Author\x001796002621\0rename\0\nR100\0notes/a.md\0notes/b \xed\x95\x9c.md\0\
        \x1ecccc\0Ann Author\x001796002620\0edit a\0\nM\0notes/a.md\0\
        \x1edddd\0Ann Author\x001796002619\0root\0\nA\0notes/a.md\0";

    fn rows(commits: &[GitCommit]) -> Vec<(&str, &str, &str, Option<&str>)> {
        commits
            .iter()
            .map(|c| {
                (
                    c.oid.as_str(),
                    c.status.as_str(),
                    c.path.as_str(),
                    c.old_path.as_deref(),
                )
            })
            .collect()
    }

    #[test]
    fn follows_a_rename_into_older_commits() {
        let commits = parse_log(FOLLOW, "notes/b \u{d55c}.md");
        assert_eq!(
            rows(&commits),
            vec![
                ("aaaa", "M", "notes/b \u{d55c}.md", None),
                ("bbbb", "R", "notes/b \u{d55c}.md", Some("notes/a.md")),
                ("cccc", "M", "notes/a.md", None),
                ("dddd", "A", "notes/a.md", None),
            ]
        );
        assert_eq!(
            (commits[0].author.as_str(), commits[0].subject.as_str()),
            ("Ann Author", "add three")
        );
        assert_eq!(commits[3].time, 1_796_002_619_000.0);
    }

    #[test]
    fn takes_the_followed_entry_and_stops_at_a_cut() {
        // Two entries in one commit, a subject with an RS in it, then a record cut short.
        let out = b"\x1e1111\0A\x001\0two \x1e files\0\nM\0other.md\0C075\0src.md\0f.md\0\
            \x1e2222\0A\x002\0older\0\nM\0src.md\0\
            \x1e3333\0A\0";
        let commits = parse_log(out, "f.md");
        assert_eq!(
            rows(&commits),
            vec![
                ("1111", "C", "f.md", Some("src.md")),
                ("2222", "M", "src.md", None)
            ]
        );
        assert_eq!(commits[0].subject, "two \u{1e} files");
        assert!(parse_log(b"", "f.md").is_empty());
    }

    #[test]
    fn locates_the_working_tree() {
        let dir = std::env::temp_dir().join(format!("mininote-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo/.git")).unwrap();
        std::fs::create_dir_all(dir.join("repo/notes/sub")).unwrap();
        let at = locate(&dir.join("repo/notes/sub/a.md")).unwrap();
        assert_eq!(
            (at.top, at.path.as_str()),
            (dir.join("repo"), "notes/sub/a.md")
        );
        // A submodule or a linked worktree has a `.git` file: the nearest one wins.
        std::fs::write(
            dir.join("repo/notes/.git"),
            "gitdir: ../.git/modules/notes\n",
        )
        .unwrap();
        let at = locate(&dir.join("repo/notes/sub/a.md")).unwrap();
        assert_eq!(
            (at.top, at.path.as_str()),
            (dir.join("repo/notes"), "sub/a.md")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cuts_a_patch_at_a_line_end() {
        let patch = patch_text(b"@@ -1 +1 @@\n-a\n+b".to_vec(), true);
        assert_eq!(
            (patch.text.as_str(), patch.truncated),
            ("@@ -1 +1 @@\n-a\n", true)
        );
        assert_eq!(patch_text(b"x\n".to_vec(), false).text, "x\n");
    }
}
