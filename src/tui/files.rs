//! The browser that picks the files to attach to a message.
//!
//! The files of a message are what it carries: Teams keeps them in
//! `OneDrive` or `SharePoint`, and the message points at them there. This
//! is the way of choosing which files those are — the folders and the
//! files of a directory, a filter that narrows them as you type, and
//! marks for the files that are to go together.
//!
//! The browser is the one place in the interface that looks at the
//! machine rather than at Teams, so it reads nothing but names and
//! sizes: what is in a folder, and how big each thing in it is.

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::fuzzy;

/// How many entries are on show at once.
const WINDOW: usize = 14;

/// What an entry in the browser is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The folder above.
    Parent,
    /// A folder to go into.
    Dir,
    /// A file to attach.
    File,
}

/// A thing in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name on show.
    pub name: String,
    /// Where it is.
    pub path: PathBuf,
    /// What it is.
    pub kind: Kind,
    /// How big it is, in bytes; zero for a folder.
    pub size: u64,
}

/// What the browser did with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserAction {
    /// Nothing worth acting on.
    None,
    /// These files were chosen.
    Chosen(Vec<PathBuf>),
    /// The browser was dismissed.
    Cancelled,
}

/// A file waiting to go out with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The name of the file.
    pub name: String,
    /// Where it is on this machine.
    pub path: PathBuf,
    /// How big it is, in bytes.
    pub size: u64,
}

/// A browser of the files on this machine.
#[derive(Debug, Clone)]
pub struct FileBrowser {
    /// The folder being looked at.
    dir: PathBuf,
    /// Everything in it: the folder above, then the folders, then the
    /// files.
    entries: Vec<Entry>,
    /// The entries the filter keeps, as indices into `entries`.
    shown: Vec<usize>,
    /// Which of them the cursor is on.
    cursor: usize,
    /// The first of them on show.
    offset: usize,
    /// What has been typed to narrow the list.
    query: String,
    /// The files that have been marked.
    marked: Vec<PathBuf>,
    /// Why the folder could not be read, when it could not be.
    error: Option<String>,
}

impl FileBrowser {
    /// A browser over a folder.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        let mut browser = Self {
            dir: PathBuf::new(),
            entries: Vec::new(),
            shown: Vec::new(),
            cursor: 0,
            offset: 0,
            query: String::new(),
            marked: Vec::new(),
            error: None,
        };
        browser.read(dir);
        browser
    }

    /// The folder the browser opens in: the person's own folder, or
    /// the one the app was started in.
    #[must_use]
    pub fn start() -> PathBuf {
        dirs::home_dir()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// The folder being looked at.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// What has been typed to narrow the list.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Why the folder could not be read, when it could not be.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The entries on show, best match first.
    #[must_use]
    pub fn visible(&self) -> Vec<&Entry> {
        let end = self.offset.saturating_add(WINDOW).min(self.shown.len());
        self.shown
            .get(self.offset..end)
            .unwrap_or(&[])
            .iter()
            .filter_map(|index| self.entries.get(*index))
            .collect()
    }

    /// The entry under the cursor.
    #[must_use]
    pub fn selected(&self) -> Option<&Entry> {
        let index = *self.shown.get(self.cursor)?;
        self.entries.get(index)
    }

    /// Which of the entries the cursor is on, counting from the first
    /// that is shown.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor.saturating_sub(self.offset)
    }

    /// The files that have been marked.
    #[must_use]
    pub fn marked(&self) -> &[PathBuf] {
        &self.marked
    }

    /// Whether a file has been marked.
    #[must_use]
    pub fn is_marked(&self, path: &Path) -> bool {
        self.marked.iter().any(|marked| marked == path)
    }

    /// Mark the file under the cursor, or take the mark off it.
    ///
    /// A folder is not a file, and cannot be marked.
    pub fn toggle(&mut self) {
        let path = {
            let Some(entry) = self.selected() else {
                return;
            };
            if entry.kind != Kind::File {
                return;
            }
            entry.path.clone()
        };
        if let Some(at) = self.marked.iter().position(|marked| marked == &path) {
            self.marked.remove(at);
        } else {
            self.marked.push(path);
        }
    }

    /// What a click on a row of the list does.
    ///
    /// The cursor goes to the row, and then the thing there is taken:
    /// a folder is entered, a file is marked.
    pub fn click_at(&mut self, row: usize) {
        let index = self.offset.saturating_add(row);
        if index >= self.shown.len() {
            return;
        }
        self.cursor = index;
        let Some(shown) = self.shown.get(index).copied() else {
            return;
        };
        let Some(entry) = self.entries.get(shown).cloned() else {
            return;
        };
        match entry.kind {
            Kind::Parent => self.go_up(),
            Kind::Dir => self.read(&entry.path),
            Kind::File => self.toggle(),
        }
    }

    /// Apply a key.
    pub fn update(&mut self, key: KeyEvent) -> BrowserAction {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Up => {
                self.move_by(-1);
                BrowserAction::None
            }
            KeyCode::Down => {
                self.move_by(1);
                BrowserAction::None
            }
            KeyCode::Enter => self.choose(),
            KeyCode::Esc => BrowserAction::Cancelled,
            KeyCode::Char(' ') => {
                self.toggle();
                BrowserAction::None
            }
            KeyCode::Backspace => {
                if self.query.is_empty() {
                    self.go_up();
                } else {
                    self.query.pop();
                    self.refilter();
                }
                BrowserAction::None
            }
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.query.push(c);
                self.refilter();
                BrowserAction::None
            }
            _ => BrowserAction::None,
        }
    }

    /// Take the entry under the cursor: a folder is entered, a file is
    /// chosen.
    fn choose(&mut self) -> BrowserAction {
        let Some(entry) = self.selected().cloned() else {
            return BrowserAction::None;
        };
        match entry.kind {
            Kind::Parent => {
                self.go_up();
                BrowserAction::None
            }
            Kind::Dir => {
                self.read(&entry.path);
                BrowserAction::None
            }
            Kind::File => {
                // The marked files go when there are any; without
                // marks, the file under the cursor goes.
                if self.marked.is_empty() {
                    BrowserAction::Chosen(vec![entry.path])
                } else {
                    BrowserAction::Chosen(self.marked.clone())
                }
            }
        }
    }

    /// Read a folder, and show what is in it.
    fn read(&mut self, dir: &Path) {
        self.dir = dir.to_path_buf();
        self.entries.clear();
        self.shown.clear();
        self.cursor = 0;
        self.offset = 0;
        self.query.clear();
        self.error = None;

        if let Some(parent) = dir.parent() {
            self.entries.push(Entry {
                name: "..".to_string(),
                path: parent.to_path_buf(),
                kind: Kind::Parent,
                size: 0,
            });
        }

        match std::fs::read_dir(dir) {
            Ok(entries) => {
                let mut found: Vec<Entry> = Vec::new();
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    // The files that start with a dot are not shown:
                    // they are what the machine keeps to itself.
                    if name.starts_with('.') {
                        continue;
                    }
                    let path = entry.path();
                    let kind = if path.is_dir() {
                        Kind::Dir
                    } else if path.is_file() {
                        Kind::File
                    } else {
                        continue;
                    };
                    let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
                    found.push(Entry {
                        name,
                        path,
                        kind,
                        size,
                    });
                }
                // The folders first, then the files, each by name.
                found.sort_by(|a, b| match (a.kind, b.kind) {
                    (Kind::Dir, Kind::File) => std::cmp::Ordering::Less,
                    (Kind::File, Kind::Dir) => std::cmp::Ordering::Greater,
                    _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                });
                self.entries.extend(found);
            }
            Err(err) => self.error = Some(format!("{}: {err}", dir.display())),
        }
        self.refilter();
    }

    /// Go to the folder above.
    fn go_up(&mut self) {
        let Some(parent) = self.dir.parent().map(Path::to_path_buf) else {
            return;
        };
        self.read(&parent);
    }

    /// Move the cursor along the list.
    fn move_by(&mut self, by: isize) {
        let count = i32::try_from(self.shown.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        let current = i32::try_from(self.cursor).unwrap_or(0);
        let step = i32::try_from(by).unwrap_or(0);
        let next = (current + step).clamp(0, count - 1);
        self.cursor = usize::try_from(next).unwrap_or(0);
        self.reveal();
    }

    /// Keep the cursor on show.
    fn reveal(&mut self) {
        if self.cursor < self.offset {
            self.offset = self.cursor;
        } else if self.cursor >= self.offset.saturating_add(WINDOW) {
            self.offset = self.cursor + 1 - WINDOW;
        }
        let last = self.shown.len().saturating_sub(WINDOW);
        self.offset = self.offset.min(last);
    }

    /// Narrow the list to what the query matches, best match first.
    ///
    /// The folder above is always on show: it is the way out of here,
    /// and it is not a thing the filter is about.
    fn refilter(&mut self) {
        let mut shown: Vec<usize> = Vec::new();
        if let Some(parent) = self
            .entries
            .iter()
            .position(|entry| entry.kind == Kind::Parent)
        {
            shown.push(parent);
        }
        let mut scored: Vec<(i32, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind != Kind::Parent)
            .filter_map(|(index, entry)| {
                fuzzy::score(&self.query, &entry.name).map(|m| (m.score, index))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        shown.extend(scored.into_iter().map(|(_, index)| index));
        self.shown = shown;
        self.cursor = 0;
        self.offset = 0;
    }
}

/// The size of a file, as it is shown.
#[must_use]
pub fn size_label(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    match bytes {
        b if b < KIB => format!("{b} B"),
        b if b < MIB => format!("{} KB", b / KIB),
        b => {
            // The tenths, without a float to lose precision in.
            let tenths = (b % MIB) * 10 / MIB;
            format!("{}.{tenths} MB", b / MIB)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::testkit::OrDie;

    /// A folder with a few things in it, made for one test.
    fn tree(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("boomslang-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).or_die("a folder");
        std::fs::write(dir.join("notes.txt"), b"notes").or_die("a file");
        std::fs::write(dir.join("photo.png"), b"photo").or_die("a file");
        std::fs::write(dir.join("docs/report.md"), b"report").or_die("a file");
        dir
    }

    /// A keystroke.
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// The names on show.
    fn names(browser: &FileBrowser) -> Vec<String> {
        browser
            .visible()
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    }

    #[test]
    fn a_folder_is_listed_with_what_is_in_it() {
        let dir = tree("listed");
        let browser = FileBrowser::new(&dir);
        let names = names(&browser);
        // The folder above, then the folders, then the files.
        assert_eq!(names, ["..", "docs", "notes.txt", "photo.png"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_hidden_files_are_not_shown() {
        let dir = tree("hidden");
        std::fs::write(dir.join(".secret"), b"x").or_die("a file");
        let browser = FileBrowser::new(&dir);
        assert!(!names(&browser).contains(&".secret".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_cursor_stops_at_the_ends() {
        let dir = tree("ends");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Up));
        assert_eq!(browser.cursor(), 0);
        for _ in 0..10 {
            let _ = browser.update(key(KeyCode::Down));
        }
        assert_eq!(
            browser.selected().map(|entry| entry.name.clone()),
            Some("photo.png".to_string())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn typing_narrows_the_list() {
        let dir = tree("filter");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Char('n')));
        let _ = browser.update(key(KeyCode::Char('o')));
        let names = names(&browser);
        assert!(names.contains(&"notes.txt".to_string()), "{names:?}");
        assert!(!names.contains(&"photo.png".to_string()), "{names:?}");
        // The folder above is always there.
        assert!(names.contains(&"..".to_string()), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backspace_widens_the_list_again() {
        let dir = tree("backspace");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Char('n')));
        let _ = browser.update(key(KeyCode::Backspace));
        assert_eq!(names(&browser).len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_is_entered_and_left_again() {
        let dir = tree("enter");
        let mut browser = FileBrowser::new(&dir);
        // Onto the folder.
        let _ = browser.update(key(KeyCode::Down));
        assert_eq!(
            browser.selected().map(|entry| entry.name.clone()),
            Some("docs".to_string())
        );
        let _ = browser.update(key(KeyCode::Enter));
        assert_eq!(browser.dir(), dir.join("docs"));
        assert!(names(&browser).contains(&"report.md".to_string()));
        // And back out of it.
        let _ = browser.update(key(KeyCode::Backspace));
        assert_eq!(browser.dir(), dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn enter_on_a_file_chooses_it() {
        let dir = tree("choose");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Down));
        assert_eq!(
            browser.selected().map(|entry| entry.name.clone()),
            Some("notes.txt".to_string())
        );
        let action = browser.update(key(KeyCode::Enter));
        assert_eq!(action, BrowserAction::Chosen(vec![dir.join("notes.txt")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn space_marks_a_file_and_keeps_it_across_folders() {
        let dir = tree("marks");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Char(' ')));
        assert_eq!(browser.marked(), [dir.join("notes.txt")]);
        // Into another folder and back.
        let _ = browser.update(key(KeyCode::Up));
        let _ = browser.update(key(KeyCode::Enter));
        let _ = browser.update(key(KeyCode::Backspace));
        assert_eq!(browser.marked(), [dir.join("notes.txt")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn space_again_takes_the_mark_off() {
        let dir = tree("unmark");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Char(' ')));
        let _ = browser.update(key(KeyCode::Char(' ')));
        assert_eq!(browser.marked().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_marked_files_are_chosen_together() {
        let dir = tree("together");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Char(' ')));
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Char(' ')));
        let action = browser.update(key(KeyCode::Enter));
        assert_eq!(
            action,
            BrowserAction::Chosen(vec![dir.join("notes.txt"), dir.join("photo.png")])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_cannot_be_marked() {
        let dir = tree("nomark");
        let mut browser = FileBrowser::new(&dir);
        let _ = browser.update(key(KeyCode::Down));
        let _ = browser.update(key(KeyCode::Char(' ')));
        assert_eq!(browser.marked().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn escape_gives_up() {
        let dir = tree("escape");
        let mut browser = FileBrowser::new(&dir);
        assert_eq!(browser.update(key(KeyCode::Esc)), BrowserAction::Cancelled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_cannot_be_read_says_so() {
        let browser = FileBrowser::new(Path::new("/nowhere/at/all"));
        assert!(browser.error().is_some());
        // Only the way out is on show.
        assert_eq!(names(&browser), [".."]);
    }

    #[test]
    fn the_size_of_a_file_is_shown_in_readable_units() {
        assert_eq!(size_label(512), "512 B");
        assert_eq!(size_label(2048), "2 KB");
        assert_eq!(size_label(3 * 1024 * 1024), "3.0 MB");
    }
}
