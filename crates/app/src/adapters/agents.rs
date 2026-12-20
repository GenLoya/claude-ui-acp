//! Reads and writes the subagent definition files of one folder.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use domain::subagent::Definition;

#[derive(Clone, Debug, PartialEq)]
pub struct AgentFile {
    pub path: PathBuf,
    /// The error is why the file is not a definition.
    pub definition: Result<Definition, String>,
}

/// The `.md` files of `folder` by name. A missing folder has none.
pub fn list(folder: &Path) -> io::Result<Vec<AgentFile>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "md") && path.is_file() {
            let definition = fs::read_to_string(&path)
                .map_err(|error| error.to_string())
                .and_then(|text| Definition::parse(&text));
            files.push(AgentFile { path, definition });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Writes a new file, or the one at `path`. It never replaces another file.
/// The error is a reason to show the user.
pub fn save(folder: &Path, path: Option<&Path>, definition: &Definition) -> Result<(), String> {
    if let Some(problem) = definition.problem() {
        return Err(problem.into());
    }
    let target = folder.join(definition.file_name());
    let text = definition.to_text();
    let failed = |error: io::Error| format!("Cannot write {}: {error}", target.display());
    // A changed name does not rename the file: Claude Code reads the name inside it.
    if let Some(path) = path {
        return fs::write(path, text).map_err(failed);
    }
    fs::create_dir_all(folder).map_err(failed)?;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
    {
        Ok(mut file) => file.write_all(text.as_bytes()).map_err(failed),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            Err(format!("{} already exists", target.display()))
        }
        Err(error) => Err(failed(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(name: &str) -> Definition {
        let mut definition = Definition::default();
        definition.name = name.into();
        definition.description = "Reviews".into();
        definition
    }

    #[test]
    fn creates_lists_and_edits_without_replacing_files() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(".claude/agents");
        assert_eq!(list(&folder).unwrap(), []);

        save(&folder, None, &definition("reviewer")).unwrap();
        let error = save(&folder, None, &definition("reviewer")).unwrap_err();
        assert!(error.contains("reviewer.md already exists"), "{error}");
        assert!(save(&folder, None, &definition("../out")).is_err());

        fs::write(folder.join("broken.md"), "no frontmatter").unwrap();
        fs::write(folder.join("notes.txt"), "").unwrap();
        let files = list(&folder).unwrap();
        assert_eq!(files.len(), 2);
        assert!(files[0].path.ends_with("broken.md") && files[0].definition.is_err());

        let mut edited = files[1].definition.clone().unwrap();
        edited.description = "Reviews twice".into();
        save(&folder, Some(&files[1].path), &edited).unwrap();
        assert_eq!(
            list(&folder).unwrap()[1]
                .definition
                .as_ref()
                .unwrap()
                .description,
            "Reviews twice"
        );
    }
}
