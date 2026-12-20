//! Adding and removing projects. Neither touches the folder itself.

use std::path::Path;

use crate::state::{AppState, Owner, Project, Tab};

impl Project {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

impl AppState {
    /// Returns whether the folder was not a project yet.
    pub fn add_project(&mut self, path: &Path) -> bool {
        let is_new = !self.projects.iter().any(|project| project.path == path);
        if is_new {
            self.projects.push(Project {
                path: path.to_owned(),
                muted: false,
            });
        }
        is_new
    }

    /// Also closes the project's tabs and unlinks its reminders.
    pub fn remove_project(&mut self, path: &Path) {
        self.projects.retain(|project| project.path != path);
        let owner = Owner::Project(path.to_owned());
        self.layout.retain_all_tabs(|tab| match tab {
            Tab::Chat { owner: of, .. } => *of != owner,
            Tab::File { project, .. } | Tab::Diff { project, .. } => project != path,
        });
        self.unlink_reminders(&owner);
    }

    pub(crate) fn unlink_reminders(&mut self, owner: &Owner) {
        for reminder in &mut self.reminders {
            if reminder.link.as_ref() == Some(owner) {
                reminder.link = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_added_once() {
        let mut state = AppState::default();
        assert!(state.add_project(Path::new("/work/app")));
        assert!(!state.add_project(Path::new("/work/app")));
        assert!(state.add_project(Path::new("/other/app")));
        assert_eq!(state.projects.len(), 2);
        assert_eq!(state.projects[0].name(), "app");
    }

    #[test]
    fn removing_a_project_closes_only_its_tabs() {
        let mut state = AppState::default();
        for path in ["/a", "/b"] {
            state.add_project(Path::new(path));
            let owner = Owner::Project(path.into());
            state.layout.open_tab(Tab::Chat {
                owner,
                session_id: path.into(),
            });
            state.layout.open_tab(Tab::File {
                project: path.into(),
                path: "/x".into(),
            });
        }
        state.remove_project(Path::new("/a"));
        assert_eq!(state.projects.len(), 1);
        assert_eq!(state.layout.tabs.len(), 2);
        assert_eq!(state.layout.active_tab, Some(1));
    }
}
