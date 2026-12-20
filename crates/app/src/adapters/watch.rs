//! Reports changes on disk.

use std::path::{Path, PathBuf};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

/// Watches until it is dropped.
pub struct Watch {
    _watcher: RecommendedWatcher,
}

/// Reports the paths that are created, changed, renamed or deleted in `folder`.
pub fn watch(
    folder: &Path,
    recursive: bool,
) -> notify::Result<(Watch, UnboundedReceiver<Vec<PathBuf>>)> {
    let (sender, receiver) = unbounded();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        match event {
            // Reading a file is not a change, and the app reads after each one.
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => {}
            Ok(event) => {
                // A closed receiver means that the watch is being dropped.
                let _ = sender.unbounded_send(event.paths);
            }
            Err(error) => eprintln!("cannot watch some files: {error}"),
        }
    })?;
    let mode = if recursive {
        RecursiveMode::Recursive
    } else {
        RecursiveMode::NonRecursive
    };
    watcher.watch(folder, mode)?;
    Ok((Watch { _watcher: watcher }, receiver))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use futures::{StreamExt as _, executor::block_on};

    use super::*;

    #[test]
    fn reports_new_changed_and_deleted_files_in_folders_below() {
        let folder = tempfile::tempdir().unwrap();
        // macOS reports real paths, and its temporary folder is a link.
        let root = folder.path().canonicalize().unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        let (_watch, mut changes) = watch(&root, true).unwrap();
        let file = root.join("sub/a.txt");
        let mut wait = || {
            while !block_on(changes.next()).unwrap().contains(&file) {}
            // Drop the other events of the same change.
            while changes.try_recv().is_ok() {}
        };
        fs::write(&file, "1").unwrap();
        wait();
        fs::remove_file(&file).unwrap();
        wait();
    }
}
