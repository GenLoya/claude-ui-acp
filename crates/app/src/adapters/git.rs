//! Runs the `git` command line. Every function blocks until git ends.

use std::{
    collections::HashMap,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// The repository's folder, which the paths of changes start from.
    pub root: PathBuf,
    /// The branch, or the short commit id when HEAD is detached.
    pub head: String,
    pub working: Vec<Change>,
    pub staged: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    /// The earlier path of a renamed file.
    pub old_path: Option<PathBuf>,
    pub kind: ChangeKind,
    /// `None` for binary files.
    pub added: Option<usize>,
    pub removed: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl Change {
    /// Every path that the change touches.
    fn paths(&self) -> impl Iterator<Item = &Path> {
        self.old_path.as_deref().into_iter().chain([&*self.path])
    }
}

/// The lines of an untracked file are counted up to this size.
const MAX_COUNTED_BYTES: u64 = 1024 * 1024;

fn git(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(folder).arg("--literal-pathspecs");
    // Reading the status must not write the index, which the app watches.
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The error is what git wrote.
fn run(command: &mut Command, input: Option<&str>) -> Result<Vec<u8>, String> {
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // When git ends without reading, its own error is the one to show.
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_owned();
    let (stderr, stdout) = (text(&output.stderr), text(&output.stdout));
    Err(match (stderr.is_empty(), stdout.is_empty()) {
        (false, _) => stderr,
        (true, false) => stdout,
        (true, true) => format!("git ended with {}", output.status),
    })
}

/// `None` when `folder` is not in a repository.
pub fn status(folder: &Path) -> Result<Option<Status>, String> {
    let root = match run(git(folder).args(["rev-parse", "--show-toplevel"]), None) {
        Ok(root) => PathBuf::from(String::from_utf8_lossy(&root).trim_end_matches(['\r', '\n'])),
        Err(error) if error.contains("not a git repository") => return Ok(None),
        Err(error) => return Err(error),
    };
    let output = run(
        git(&root).args([
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
        ]),
        None,
    )?;
    let mut status = parse_status(root, &output);
    let counts = |arguments: &[&str]| {
        run(
            git(&status.root)
                .args(["diff", "--numstat", "-z", "-M"])
                .args(arguments),
            None,
        )
        .map(|output| parse_numstat(&output))
    };
    let (working, staged) = (counts(&[])?, counts(&["--cached"])?);
    for (changes, counts) in [(&mut status.working, working), (&mut status.staged, staged)] {
        for change in changes {
            if change.kind == ChangeKind::Untracked {
                change.added = count_lines(&status.root.join(&change.path));
                change.removed = change.added.map(|_| 0);
            } else if let Some(count) = counts.get(&change.path) {
                (change.added, change.removed) = *count;
            }
        }
    }
    Ok(Some(status))
}

fn count_lines(path: &Path) -> Option<usize> {
    if path.metadata().ok()?.len() > MAX_COUNTED_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.lines().count())
}

fn parse_status(root: PathBuf, output: &[u8]) -> Status {
    let output = String::from_utf8_lossy(output);
    let mut status = Status {
        root,
        head: String::new(),
        working: Vec::new(),
        staged: Vec::new(),
    };
    let mut commit = "";
    let mut records = output.split('\0');
    while let Some(record) = records.next() {
        let change = |path: &str, old_path: Option<&str>, kind| Change {
            path: path.into(),
            old_path: old_path.map(Into::into),
            kind,
            added: None,
            removed: None,
        };
        let Some((tag, rest)) = record.split_once(' ') else {
            continue;
        };
        match tag {
            "#" => {
                if let Some(oid) = rest.strip_prefix("branch.oid ") {
                    commit = oid;
                } else if let Some(head) = rest.strip_prefix("branch.head ") {
                    status.head = match head {
                        "(detached)" => commit.chars().take(7).collect(),
                        branch => branch.to_owned(),
                    };
                }
            }
            "?" => status
                .working
                .push(change(rest, None, ChangeKind::Untracked)),
            "u" => {
                if let Some(path) = rest.splitn(10, ' ').nth(9) {
                    status
                        .working
                        .push(change(path, None, ChangeKind::Conflicted));
                }
            }
            "1" | "2" => {
                let renamed = tag == "2";
                let path = rest
                    .splitn(if renamed { 9 } else { 8 }, ' ')
                    .last()
                    .unwrap_or_default();
                let old_path = if renamed { records.next() } else { None };
                let mut letters = rest.chars();
                for changes in [&mut status.staged, &mut status.working] {
                    let kind = match letters.next() {
                        Some('M' | 'T') => ChangeKind::Modified,
                        Some('A' | 'C') => ChangeKind::Added,
                        Some('D') => ChangeKind::Deleted,
                        Some('R') => ChangeKind::Renamed,
                        _ => continue,
                    };
                    let old_path = old_path.filter(|_| kind == ChangeKind::Renamed);
                    changes.push(change(path, old_path, kind));
                }
            }
            _ => {}
        }
    }
    status
}

type Counts = (Option<usize>, Option<usize>);

fn parse_numstat(output: &[u8]) -> HashMap<PathBuf, Counts> {
    let output = String::from_utf8_lossy(output);
    let mut counts = HashMap::new();
    let mut records = output.split('\0');
    while let Some(record) = records.next() {
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // The old and new paths of a renamed file follow on their own.
        let path = if path.is_empty() {
            records.nth(1).unwrap_or_default()
        } else {
            path
        };
        // Binary files have `-` instead of counts.
        counts.insert(path.into(), (added.parse().ok(), removed.parse().ok()));
    }
    counts
}

fn with_paths<'a>(
    root: &Path,
    arguments: &[&str],
    changes: impl IntoIterator<Item = &'a Change>,
) -> Result<(), String> {
    let paths: Vec<_> = changes.into_iter().flat_map(Change::paths).collect();
    if paths.is_empty() {
        return Ok(());
    }
    run(git(root).args(arguments).arg("--").args(paths), None).map(drop)
}

pub fn stage<'a>(root: &Path, changes: impl IntoIterator<Item = &'a Change>) -> Result<(), String> {
    with_paths(root, &["add", "--all"], changes)
}

/// Unlike `restore --staged`, `reset` also works before the first commit.
pub fn unstage<'a>(
    root: &Path,
    changes: impl IntoIterator<Item = &'a Change>,
) -> Result<(), String> {
    with_paths(root, &["reset", "--quiet"], changes)
}

/// Undoes a change of the working tree. It deletes an untracked file.
pub fn discard(root: &Path, change: &Change) -> Result<(), String> {
    match change.kind {
        ChangeKind::Untracked => with_paths(root, &["clean", "--force", "--quiet"], [change]),
        _ => with_paths(root, &["restore"], [change]),
    }
}

pub fn commit(root: &Path, message: &str) -> Result<(), String> {
    run(
        git(root).args(["commit", "--quiet", "--file", "-"]),
        Some(message),
    )
    .map(drop)
}

/// The patch of one file: staged, or in the working tree against the index.
pub fn diff(folder: &Path, path: &Path, staged: bool) -> Result<String, String> {
    let Some(status) = status(folder)? else {
        return Err("This is not a Git repository".into());
    };
    let changes = if staged {
        &status.staged
    } else {
        &status.working
    };
    let Some(change) = changes.iter().find(|change| change.path == path) else {
        return Ok(String::new());
    };
    const OPTIONS: [&str; 4] = ["diff", "--no-color", "--no-ext-diff", "-M"];
    let mut command = git(&status.root);
    command.args(OPTIONS);
    let patch = if change.kind == ChangeKind::Untracked {
        command.args(["--no-index", "--", "/dev/null"]).arg(path);
        // Like `diff`, it ends with 1 when the files differ.
        let output = command
            .output()
            .map_err(|error| format!("cannot run git: {error}"))?;
        if output.status.code().is_none_or(|code| code > 1) {
            return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
        }
        output.stdout
    } else {
        if staged {
            command.arg("--cached");
        }
        run(command.arg("--").args(change.paths()), None)?
    };
    Ok(String::from_utf8_lossy(&patch).into_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    struct Repo(tempfile::TempDir);

    impl Repo {
        fn new() -> Self {
            let repo = Self(tempfile::tempdir().unwrap());
            repo.git(&["init", "--quiet", "--initial-branch", "main"]);
            for (key, value) in [
                ("user.name", "Test"),
                ("user.email", "test@example.com"),
                ("commit.gpgsign", "false"),
                ("core.autocrlf", "false"),
            ] {
                repo.git(&["config", key, value]);
            }
            repo
        }

        fn path(&self) -> &Path {
            self.0.path()
        }

        fn git(&self, arguments: &[&str]) -> String {
            let output = run(git(self.path()).args(arguments), None).unwrap();
            String::from_utf8(output).unwrap()
        }

        fn write(&self, path: &str, text: &str) {
            let path = self.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn status(&self) -> Status {
            status(self.path()).unwrap().unwrap()
        }

        fn commit_all(&self) {
            self.git(&["add", "."]);
            commit(self.path(), "all").unwrap();
        }
    }

    type Row<'a> = (&'a str, ChangeKind, Option<usize>, Option<usize>);

    fn rows(changes: &[Change]) -> Vec<Row<'_>> {
        changes
            .iter()
            .map(|it| (it.path.to_str().unwrap(), it.kind, it.added, it.removed))
            .collect()
    }

    use ChangeKind::{Added, Conflicted, Deleted, Modified, Renamed, Untracked};

    #[test]
    fn lists_changes_of_every_kind() {
        let repo = Repo::new();
        let long = "1\n2\n3\n4\n5\n6\n7\n8\n";
        for (path, text) in [
            ("a b.txt", "1\n2\n"),
            ("gone.txt", "x\n"),
            ("old.txt", long),
        ] {
            repo.write(path, text);
        }
        repo.write("image.bin", "\0\0");
        repo.commit_all();

        repo.write("a b.txt", "1\nzwei\ndrei\n");
        fs::remove_file(repo.path().join("gone.txt")).unwrap();
        repo.git(&["mv", "old.txt", "new.txt"]);
        repo.write("image.bin", "\0\x01");
        repo.write("dir/ñ [1].txt", "one\ntwo\n");
        repo.write("staged.txt", "s\n");
        repo.git(&["add", "staged.txt"]);

        let status = repo.status();
        assert_eq!(status.head, "main");
        assert_eq!(
            rows(&status.working),
            [
                ("a b.txt", Modified, Some(2), Some(1)),
                ("gone.txt", Deleted, Some(0), Some(1)),
                ("image.bin", Modified, None, None),
                ("dir/ñ [1].txt", Untracked, Some(2), Some(0)),
            ]
        );
        assert_eq!(
            rows(&status.staged),
            [
                ("new.txt", Renamed, Some(0), Some(0)),
                ("staged.txt", Added, Some(1), Some(0))
            ]
        );
        assert_eq!(
            status.staged[0].old_path.as_deref(),
            Some(Path::new("old.txt"))
        );
        // From a folder inside the repository, it is the same.
        assert_eq!(
            super::status(&repo.path().join("dir")).unwrap().unwrap(),
            status
        );
    }

    #[test]
    fn stages_unstages_and_discards() {
        let repo = Repo::new();
        repo.write("first.txt", "1\n");
        // Before the first commit too.
        stage(repo.path(), &repo.status().working).unwrap();
        unstage(repo.path(), &repo.status().staged).unwrap();
        assert_eq!(
            rows(&repo.status().working),
            [("first.txt", Untracked, Some(1), Some(0))]
        );
        repo.write("gone.txt", "x\n");
        repo.commit_all();

        repo.write("first.txt", "2\n");
        repo.write("*.txt", "a file whose name is a pattern\n");
        fs::remove_file(repo.path().join("gone.txt")).unwrap();
        let find = |status: &Status, name: &str| {
            status
                .working
                .iter()
                .find(|it| it.path == Path::new(name))
                .unwrap()
                .clone()
        };
        stage(repo.path(), [&find(&repo.status(), "*.txt")]).unwrap();
        assert_eq!(
            rows(&repo.status().staged),
            [("*.txt", Added, Some(1), Some(0))]
        );

        stage(repo.path(), &repo.status().working).unwrap();
        assert!(repo.status().working.is_empty());
        assert_eq!(repo.status().staged.len(), 3);
        unstage(repo.path(), &repo.status().staged).unwrap();
        assert_eq!(
            (repo.status().staged.len(), repo.status().working.len()),
            (0, 3)
        );

        for change in &repo.status().working {
            discard(repo.path(), change).unwrap();
        }
        assert!(repo.status().working.is_empty());
        assert_eq!(
            fs::read_to_string(repo.path().join("first.txt")).unwrap(),
            "1\n"
        );
        assert!(repo.path().join("gone.txt").exists() && !repo.path().join("*.txt").exists());
    }

    #[test]
    fn shows_conflicts_and_a_detached_head() {
        let repo = Repo::new();
        repo.write("a.txt", "base\n");
        repo.commit_all();
        repo.git(&["checkout", "--quiet", "-b", "other"]);
        repo.write("a.txt", "other\n");
        repo.commit_all();
        repo.git(&["checkout", "--quiet", "main"]);
        repo.write("a.txt", "main\n");
        repo.commit_all();
        assert!(run(git(repo.path()).args(["merge", "other"]), None).is_err());
        assert_eq!(repo.status().working[0].kind, Conflicted);
        assert_eq!(repo.status().working[0].path, Path::new("a.txt"));

        repo.git(&["merge", "--abort"]);
        repo.git(&["checkout", "--quiet", "--detach"]);
        let commit = repo.git(&["rev-parse", "HEAD"]);
        assert_eq!(repo.status().head, commit[..7]);
    }

    #[test]
    fn a_folder_outside_a_repository_has_no_status() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(status(folder.path()), Ok(None));
        assert!(status(&folder.path().join("gone")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_hook_keeps_the_staged_files() {
        use std::os::unix::fs::PermissionsExt as _;
        let repo = Repo::new();
        repo.write("a.txt", "1\n");
        stage(repo.path(), &repo.status().working).unwrap();
        let hook = repo.path().join(".git/hooks/pre-commit");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(&hook, "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(commit(repo.path(), "m"), Err("lint failed".into()));
        assert_eq!(repo.status().staged.len(), 1);

        fs::remove_file(hook).unwrap();
        commit(repo.path(), "title\n\nbody ñ").unwrap();
        assert!(repo.status().staged.is_empty());
        assert_eq!(
            repo.git(&["log", "-1", "--format=%B"]).trim(),
            "title\n\nbody ñ"
        );
    }

    #[test]
    fn diffs_the_working_tree_the_index_and_new_files() {
        let repo = Repo::new();
        repo.write("a.txt", "1\n");
        repo.commit_all();
        repo.write("a.txt", "2\n");
        stage(repo.path(), &repo.status().working).unwrap();
        repo.write("a.txt", "3\n");
        repo.write("new.txt", "n\n");
        let diff = |path: &str, staged| diff(repo.path(), Path::new(path), staged).unwrap();
        assert!(diff("a.txt", true).contains("-1\n+2\n"));
        assert!(diff("a.txt", false).contains("-2\n+3\n"));
        assert!(diff("new.txt", false).contains("+n\n"));
        assert_eq!(diff("same.txt", false), "");
    }
}
