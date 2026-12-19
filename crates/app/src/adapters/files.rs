//! Lists a project's files.

use std::path::Path;

use ignore::WalkBuilder;

/// Larger folders, such as a home folder, are listed in part.
const MAX_FILES: usize = 100_000;

/// The files that `.gitignore` leaves, as paths from `folder` with `/`.
pub fn project_files(folder: &Path) -> Vec<String> {
    WalkBuilder::new(folder)
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build()
        // A folder that cannot be read only leaves its files out.
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let path = entry.path().strip_prefix(folder).ok()?.to_str()?;
            Some(if cfg!(windows) { path.replace('\\', "/") } else { path.to_owned() })
        })
        .take(MAX_FILES)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn lists_hidden_files_but_not_ignored_ones() {
        let folder = tempfile::tempdir().unwrap();
        for path in [".git/config", ".github/ci.yml", "src/a.rs", "target/b", ".gitignore"] {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "target\n").unwrap();
        }
        let mut files = project_files(folder.path());
        files.sort();
        assert_eq!(files, [".github/ci.yml", ".gitignore", "src/a.rs"]);
    }
}
