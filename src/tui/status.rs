//! The picker that sets your own presence and status message.
//!
//! Clicking the presence at the top of the window opens it. The states
//! are a list with the cursor on the one you are in now, and the line
//! under the name is edited in the box below it.
//!
//! Only what was changed is sent: the presence goes when the cursor
//! has moved, and the message when the words have been touched. A
//! picker that is opened and closed again changes nothing.

use cornichon::{EditorAction, TextEditor};
use crossterm::event::{KeyCode, KeyEvent};

use crate::api::presence::{self, STATES, State};

/// How many states are on show at once.
const WINDOW: usize = 5;

/// What the picker did with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusAction {
    /// Nothing worth acting on.
    None,
    /// The status should be set: this state, and this message.
    ///
    /// Either one is missing when it was not changed, and then it is
    /// left as it is.
    Apply {
        /// The presence to set.
        state: Option<&'static str>,
        /// The message under the name; empty takes it back.
        message: Option<String>,
    },
    /// The picker was dismissed.
    Cancelled,
}

/// The picker of your own status.
#[derive(Debug, Clone)]
pub struct StatusPicker {
    /// Which of the states the cursor is on.
    selected: usize,
    /// The first state on show.
    offset: usize,
    /// Whether the cursor has moved; until it has, the presence stays
    /// as it is.
    moved: bool,
    /// The message being written.
    editor: TextEditor,
    /// The message as it was, so a change can be told from none.
    original: String,
}

impl StatusPicker {
    /// A picker with the cursor on the state the person is in now, and
    /// their message in the box.
    pub fn new(presence: Option<&str>, message: Option<&str>) -> Self {
        let selected = presence.and_then(presence::state_for).unwrap_or(0);
        let original = message.unwrap_or_default().to_string();
        let mut picker = Self {
            selected,
            offset: 0,
            moved: false,
            editor: TextEditor::default(),
            original: original.clone(),
        };
        picker.editor.set(&original);
        picker.reveal();
        picker
    }

    /// The state under the cursor, as the API wants it.
    pub fn state(&self) -> &'static str {
        STATES
            .get(self.selected)
            .map_or("available", |state| state.name)
    }

    /// The states on show.
    pub fn visible(&self) -> &[State] {
        STATES
            .get(self.offset..self.offset.saturating_add(WINDOW))
            .unwrap_or(&[])
    }

    /// The message being written.
    pub fn message(&self) -> &str {
        self.editor.text()
    }

    /// The message broken into rows, and where the cursor is in it.
    pub fn message_layout(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        self.editor.layout(width)
    }

    /// Choose a state by name, as a click on its row does, and say
    /// what should be set.
    pub fn choose(&mut self, name: &str) -> StatusAction {
        if let Some(index) = STATES.iter().position(|state| state.name == name) {
            self.selected = index;
            self.moved = true;
            self.reveal();
        }
        self.apply()
    }

    /// Apply a key.
    pub fn update(&mut self, key: KeyEvent) -> StatusAction {
        match key.code {
            // The list is up and down; the words are left and right.
            KeyCode::Up => {
                self.move_by(-1);
                StatusAction::None
            }
            KeyCode::Down => {
                self.move_by(1);
                StatusAction::None
            }
            // Enter applies, so the editor never sees it and cannot
            // start a second line.
            KeyCode::Enter => self.apply(),
            KeyCode::Esc => StatusAction::Cancelled,
            _ => match self.editor.update(key) {
                EditorAction::Submit(text) => {
                    self.editor.set(&text);
                    self.apply()
                }
                EditorAction::Cancel => StatusAction::Cancelled,
                EditorAction::Changed | EditorAction::None => StatusAction::None,
            },
        }
    }

    /// The status to set: the state, if the cursor moved, and the
    /// message, if the words changed.
    fn apply(&self) -> StatusAction {
        StatusAction::Apply {
            state: self.moved.then(|| self.state()),
            message: self.changed_message(),
        }
    }

    /// The message, when it is not what it was.
    fn changed_message(&self) -> Option<String> {
        // A status message is one line, so a line break in the middle
        // of it is a space.
        let text = self.editor.text().replace(['\n', '\r'], " ");
        let text = text.trim();
        if text == self.original.trim() {
            return None;
        }
        Some(text.to_string())
    }

    /// Move the cursor along the list.
    fn move_by(&mut self, by: isize) {
        let count = i32::try_from(STATES.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        let current = i32::try_from(self.selected).unwrap_or(0);
        let step = i32::try_from(by).unwrap_or(0);
        let next = (current + step).clamp(0, count - 1);
        self.selected = usize::try_from(next).unwrap_or(0);
        self.moved = true;
        self.reveal();
    }

    /// Keep the cursor on show.
    fn reveal(&mut self) {
        if self.selected < self.offset {
            self.offset = self.selected;
        } else if self.selected >= self.offset.saturating_add(WINDOW) {
            self.offset = self.selected + 1 - WINDOW;
        }
        let last = STATES.len().saturating_sub(WINDOW);
        self.offset = self.offset.min(last);
    }
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyModifiers;

    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(picker: &mut StatusPicker, text: &str) {
        for ch in text.chars() {
            let _ = picker.update(key(KeyCode::Char(ch)));
        }
    }

    #[test]
    fn the_cursor_starts_on_the_state_the_person_is_in() {
        let picker = StatusPicker::new(Some("Away"), None);
        assert_eq!(picker.state(), "away");
        let busy = StatusPicker::new(Some("Busy (InACall)"), None);
        assert_eq!(busy.state(), "inacall");
        // A presence that is not a state leaves the cursor at the top.
        let unknown = StatusPicker::new(Some("PresenceUnknown"), None);
        assert_eq!(unknown.state(), "available");
    }

    #[test]
    fn the_list_scrolls_to_keep_the_cursor_on_show() {
        let mut picker = StatusPicker::new(None, None);
        for _ in 0..6 {
            let _ = picker.update(key(KeyCode::Down));
        }
        let visible = picker.visible();
        assert_eq!(visible.len(), WINDOW);
        assert_eq!(visible.first().map(|s| s.name), Some("inacall"));
        assert!(visible.iter().any(|s| s.name == picker.state()));
    }

    #[test]
    fn the_cursor_stops_at_the_ends() {
        let mut picker = StatusPicker::new(None, None);
        let _ = picker.update(key(KeyCode::Up));
        assert_eq!(picker.state(), "available");
        for _ in 0..30 {
            let _ = picker.update(key(KeyCode::Down));
        }
        assert_eq!(picker.state(), "offline");
    }

    #[test]
    fn the_words_go_into_the_message() {
        let mut picker = StatusPicker::new(None, None);
        typed(&mut picker, "heads down");
        assert_eq!(picker.message(), "heads down");
    }

    #[test]
    fn only_what_was_changed_is_sent() {
        let mut picker = StatusPicker::new(Some("Away"), Some("heads down"));
        let action = picker.update(key(KeyCode::Enter));
        assert_eq!(
            action,
            StatusAction::Apply {
                state: None,
                message: None,
            }
        );
    }

    #[test]
    fn the_state_goes_when_the_cursor_moves() {
        let mut picker = StatusPicker::new(Some("Away"), None);
        let _ = picker.update(key(KeyCode::Down));
        let action = picker.update(key(KeyCode::Enter));
        assert_eq!(
            action,
            StatusAction::Apply {
                state: Some("offline"),
                message: None,
            }
        );
    }

    #[test]
    fn the_message_goes_when_the_words_change() {
        let mut picker = StatusPicker::new(Some("Away"), Some("heads down"));
        for _ in 0.."heads down".len() {
            let _ = picker.update(key(KeyCode::Backspace));
        }
        typed(&mut picker, "on a call");
        let action = picker.update(key(KeyCode::Enter));
        assert_eq!(
            action,
            StatusAction::Apply {
                state: None,
                message: Some("on a call".to_string()),
            }
        );
    }

    #[test]
    fn an_empty_message_takes_the_old_one_back() {
        let mut picker = StatusPicker::new(Some("Away"), Some("heads down"));
        for _ in 0.."heads down".len() {
            let _ = picker.update(key(KeyCode::Backspace));
        }
        let action = picker.update(key(KeyCode::Enter));
        assert_eq!(
            action,
            StatusAction::Apply {
                state: None,
                message: Some(String::new()),
            }
        );
    }

    #[test]
    fn a_state_can_be_chosen_by_name() {
        let mut picker = StatusPicker::new(Some("Away"), None);
        let action = picker.choose("available");
        assert_eq!(
            action,
            StatusAction::Apply {
                state: Some("available"),
                message: None,
            }
        );
        assert_eq!(picker.state(), "available");
    }

    #[test]
    fn a_state_that_is_not_on_show_is_still_chosen() {
        let mut picker = StatusPicker::new(Some("Away"), None);
        let action = picker.choose("available");
        assert!(matches!(
            action,
            StatusAction::Apply {
                state: Some("available"),
                message: None,
            }
        ));
        assert_eq!(picker.state(), "available");
    }

    #[test]
    fn escape_gives_up() {
        let mut picker = StatusPicker::new(None, None);
        assert_eq!(picker.update(key(KeyCode::Esc)), StatusAction::Cancelled);
    }
}
