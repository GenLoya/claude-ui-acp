//! Lists and reads a project's files.

use std::{
    cmp::Reverse,
    collections::HashSet,
    fs::{self, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
};

use domain::image::{Image, ImageError, ImageFormat, MAX_IMAGE_BYTES};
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
            Some(if cfg!(windows) {
                path.replace('\\', "/")
            } else {
                path.to_owned()
            })
        })
        .take(MAX_FILES)
        .collect()
}

/// What a file can be in a message.
#[derive(Debug, PartialEq)]
pub enum Attachment {
    Image(Image),
    /// Not an image, so only its path goes in the message.
    Mention(PathBuf),
    /// An image that cannot be sent, and why.
    Refused(String),
}

/// Image formats that Claude does not read. Their files are no use as text.
const OTHER_IMAGES: [&str; 8] = ["avif", "bmp", "heic", "heif", "ico", "jxl", "tif", "tiff"];

pub fn attachment(path: &Path) -> Attachment {
    let name = path.file_name().unwrap_or_default().display();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    if OTHER_IMAGES.contains(&&*extension.to_lowercase()) {
        return Attachment::Refused(format!("{name}: {}", ImageError::Format));
    }
    // Only an image is read whole.
    let mut head = Vec::new();
    let read = File::open(path).and_then(|file| file.take(16).read_to_end(&mut head));
    if read.is_err() || ImageFormat::detect(&head).is_none() {
        return Attachment::Mention(path.to_owned());
    }
    let size = fs::metadata(path).map_or(0, |metadata| metadata.len());
    if size > MAX_IMAGE_BYTES as u64 {
        return Attachment::Refused(format!("{name}: {}", ImageError::TooLarge));
    }
    match fs::read(path).map(Image::new) {
        Ok(Ok(image)) => Attachment::Image(image),
        Ok(Err(error)) => Attachment::Refused(format!("{name}: {error}")),
        Err(error) => Attachment::Refused(format!("{name}: {error}")),
    }
}

/// An entry of a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub is_folder: bool,
    /// By `.gitignore`, or the `.git` folder itself.
    pub ignored: bool,
}

impl Entry {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

/// The direct children of `folder`: folders first, then files, by name.
/// Ignored ones are left out unless `show_ignored`.
pub fn list_folder(folder: &Path, show_ignored: bool) -> io::Result<Vec<Entry>> {
    let kept: HashSet<_> = WalkBuilder::new(folder)
        .max_depth(Some(1))
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build()
        .filter_map(Result::ok)
        .map(|entry| entry.into_path())
        .collect();
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let ignored = !kept.contains(&path);
        if !ignored || show_ignored {
            entries.push(Entry {
                is_folder: path.is_dir(),
                path,
                ignored,
            });
        }
    }
    entries.sort_by_cached_key(|entry| {
        (
            Reverse(entry.is_folder),
            entry.name().to_lowercase(),
            entry.name(),
        )
    });
    Ok(entries)
}

/// Larger files are not opened in the editor.
pub const MAX_TEXT_BYTES: u64 = 5 * 1024 * 1024;

/// A NUL byte in this many first bytes marks a binary file.
const BINARY_CHECK_BYTES: usize = 8 * 1024;

#[derive(Debug, PartialEq)]
pub enum Content {
    Text(String),
    Binary,
    TooLarge,
}

pub fn read_file(path: &Path) -> io::Result<Content> {
    if fs::metadata(path)?.len() > MAX_TEXT_BYTES {
        return Ok(Content::TooLarge);
    }
    let bytes = fs::read(path)?;
    if bytes.iter().take(BINARY_CHECK_BYTES).any(|byte| *byte == 0) {
        return Ok(Content::Binary);
    }
    // Saving a file in another encoding as UTF-8 would damage it.
    Ok(String::from_utf8(bytes).map_or(Content::Binary, Content::Text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_hidden_files_but_not_ignored_ones() {
        let folder = tempfile::tempdir().unwrap();
        for path in [
            ".git/config",
            ".github/ci.yml",
            "src/a.rs",
            "target/b",
            ".gitignore",
        ] {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "target\n").unwrap();
        }
        let mut files = project_files(folder.path());
        files.sort();
        assert_eq!(files, [".github/ci.yml", ".gitignore", "src/a.rs"]);
    }

    #[test]
    fn lists_one_folder_with_folders_first() {
        let root = tempfile::tempdir().unwrap();
        for path in [
            ".git/HEAD",
            "b.txt",
            "A.txt",
            "src/deep/x",
            "target/x",
            ".gitignore",
            "lib/y",
        ] {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "target\n*.log\n").unwrap();
        }
        fs::write(root.path().join("src/a.log"), "").unwrap();
        let list = |folder: &str, show_ignored| {
            let entries = list_folder(&root.path().join(folder), show_ignored).unwrap();
            entries
                .iter()
                .map(|it| (it.name(), it.ignored))
                .collect::<Vec<_>>()
        };
        let named = |names: &[(&str, bool)]| -> Vec<_> {
            names
                .iter()
                .map(|(name, ignored)| ((*name).to_owned(), *ignored))
                .collect()
        };
        let kept = [
            ("lib", false),
            ("src", false),
            (".gitignore", false),
            ("A.txt", false),
            ("b.txt", false),
        ];
        assert_eq!(list("", false), named(&kept));
        assert_eq!(
            list("", true)[..4],
            named(&[
                (".git", true),
                ("lib", false),
                ("src", false),
                ("target", true)
            ])
        );
        // The `.gitignore` of a parent folder counts.
        assert_eq!(list("src", false), named(&[("deep", false)]));
        assert!(list_folder(&root.path().join("gone"), false).is_err());
    }

    #[test]
    fn tells_text_from_binary_and_large_files() {
        let folder = tempfile::tempdir().unwrap();
        let read = |bytes: &[u8]| {
            let path = folder.path().join("file");
            fs::write(&path, bytes).unwrap();
            read_file(&path).unwrap()
        };
        assert_eq!(
            read("fn ñ() {}\r\n".as_bytes()),
            Content::Text("fn ñ() {}\r\n".into())
        );
        assert_eq!(read(b""), Content::Text(String::new()));
        assert_eq!(read(b"PNG\0\x01"), Content::Binary);
        assert_eq!(read(b"caf\xe9"), Content::Binary);
        let limit = usize::try_from(MAX_TEXT_BYTES).unwrap();
        assert!(matches!(read(&vec![b'a'; limit]), Content::Text(_)));
        assert_eq!(read(&vec![b'a'; limit + 1]), Content::TooLarge);
        assert!(read_file(&folder.path().join("gone")).is_err());
    }

    #[test]
    fn attaches_images_and_mentions_other_files() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            fs::write(&path, bytes).unwrap();
            path
        };
        // The bytes count, not the name.
        let Attachment::Image(image) = attachment(&file("photo.txt", b"GIF89a...")) else {
            panic!("no image")
        };
        assert_eq!(image.format, ImageFormat::Gif);
        let text = file("fake.png", b"hello");
        assert_eq!(attachment(&text), Attachment::Mention(text.clone()));
        let folder_path = folder.path().to_owned();
        assert_eq!(
            attachment(&folder_path),
            Attachment::Mention(folder_path.clone())
        );

        let mut large = b"GIF89a".to_vec();
        large.resize(MAX_IMAGE_BYTES + 1, 0);
        for (path, reason) in [
            (file("large.gif", &large), "5 MB"),
            (file("scan.TIFF", b"II*"), "PNG"),
        ] {
            let Attachment::Refused(message) = attachment(&path) else {
                panic!("{path:?}")
            };
            assert!(message.contains(reason), "{message}");
        }
    }
}
