//! The picker that chooses a reaction for a message.
//!
//! Teams has a handful of reactions, and Graph wants the character
//! itself: a thumbs up is `👍`, not `like`. The picker offers the ones
//! people actually use, and the number keys pick one straight away.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The reactions on offer: the character Graph wants, and its name.
pub const REACTIONS: [(&str, &str); 6] = [
    ("👍", "like"),
    ("💖", "heart"),
    ("😂", "laugh"),
    ("😮", "surprised"),
    ("😢", "sad"),
    ("😡", "angry"),
];

/// What the picker did with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReactionAction {
    /// Nothing worth acting on.
    None,
    /// A reaction was picked.
    Picked(String),
    /// The picker was dismissed.
    Cancelled,
}

/// A picker of reactions.
#[derive(Debug, Clone, Default)]
pub struct ReactionPicker {
    /// Which of the reactions the cursor is on.
    selected: usize,
}

impl ReactionPicker {
    /// A picker with the cursor on the first reaction.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The reaction under the cursor, as Graph wants it.
    pub fn selected(&self) -> &'static str {
        REACTIONS
            .get(self.selected)
            .map_or("👍", |(emoji, _)| *emoji)
    }

    /// Which of the reactions the cursor is on.
    pub const fn cursor(&self) -> usize {
        self.selected
    }

    /// Apply a key.
    pub fn update(&mut self, key: KeyEvent) -> ReactionAction {
        match key.code {
            KeyCode::Left | KeyCode::Up => {
                self.move_by(-1);
                ReactionAction::None
            }
            KeyCode::Right | KeyCode::Down => {
                self.move_by(1);
                ReactionAction::None
            }
            KeyCode::Enter => ReactionAction::Picked(self.selected().to_string()),
            KeyCode::Esc => ReactionAction::Cancelled,
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .contains(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                // The number keys pick a reaction without moving to it.
                let Some(digit) = c.to_digit(10) else {
                    return ReactionAction::None;
                };
                let Some(index) = usize::try_from(digit).ok().and_then(|d| d.checked_sub(1)) else {
                    return ReactionAction::None;
                };
                if index >= REACTIONS.len() {
                    return ReactionAction::None;
                }
                self.selected = index;
                ReactionAction::Picked(self.selected().to_string())
            }
            _ => ReactionAction::None,
        }
    }

    /// Move the cursor, wrapping at the ends.
    fn move_by(&mut self, by: i32) {
        let count = i32::try_from(REACTIONS.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        let current = i32::try_from(self.selected).unwrap_or(0);
        self.selected = usize::try_from((current + by).rem_euclid(count)).unwrap_or(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn the_picker_starts_on_the_thumbs_up() {
        let picker = ReactionPicker::new();
        assert_eq!(picker.selected(), "👍");
        assert_eq!(picker.cursor(), 0);
    }

    #[test]
    fn the_arrow_keys_move_the_cursor() {
        let mut picker = ReactionPicker::new();
        let _ = picker.update(key(KeyCode::Right));
        assert_eq!(picker.selected(), "💖");
        let _ = picker.update(key(KeyCode::Left));
        assert_eq!(picker.selected(), "👍");
    }

    #[test]
    fn the_cursor_wraps_at_the_ends() {
        let mut picker = ReactionPicker::new();
        let _ = picker.update(key(KeyCode::Left));
        assert_eq!(picker.selected(), "😡");
        let _ = picker.update(key(KeyCode::Right));
        assert_eq!(picker.selected(), "👍");
    }

    #[test]
    fn enter_picks_the_reaction_under_the_cursor() {
        let mut picker = ReactionPicker::new();
        let _ = picker.update(key(KeyCode::Down));
        let action = picker.update(key(KeyCode::Enter));
        assert_eq!(action, ReactionAction::Picked("💖".to_string()));
    }

    #[test]
    fn a_number_picks_the_reaction_at_once() {
        let mut picker = ReactionPicker::new();
        let action = picker.update(key(KeyCode::Char('3')));
        assert_eq!(action, ReactionAction::Picked("😂".to_string()));
        assert_eq!(picker.cursor(), 2);
    }

    #[test]
    fn a_number_outside_the_list_picks_nothing() {
        let mut picker = ReactionPicker::new();
        let action = picker.update(key(KeyCode::Char('9')));
        assert_eq!(action, ReactionAction::None);
        assert_eq!(picker.cursor(), 0);
    }

    #[test]
    fn escape_gives_up() {
        let mut picker = ReactionPicker::new();
        let action = picker.update(key(KeyCode::Esc));
        assert_eq!(action, ReactionAction::Cancelled);
    }
}
