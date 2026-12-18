//! The picker that turns `@` into a mention.
//!
//! The people come from the chat that is open: a mention can only name
//! somebody who is in it. The query is fuzzy, so `sbak` finds "Steven
//! Baker" and `sbaker@` finds the same person's address.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::mentions::DraftMention;
use crate::tui::fuzzy;

/// A person a message can mention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The person, as the compose box will name them.
    pub draft: DraftMention,
    /// The address they write from, when Graph says.
    pub email: Option<String>,
}

impl Candidate {
    /// How well the query fits this person, by name or by address.
    fn score(&self, query: &str) -> Option<i32> {
        if query.is_empty() {
            return Some(0);
        }
        let by_name = fuzzy::score(query, &self.draft.name).map(|m| m.score);
        let by_email = self
            .email
            .as_deref()
            .and_then(|email| fuzzy::score(query, email).map(|m| m.score));
        match (by_name, by_email) {
            (Some(name), Some(email)) => Some(name.max(email)),
            (Some(name), None) => Some(name),
            (None, Some(email)) => Some(email),
            (None, None) => None,
        }
    }
}

/// What the mention picker did with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MentionAction {
    /// Nothing worth acting on.
    None,
    /// A person was picked.
    Picked(Candidate),
    /// The picker was dismissed.
    Cancelled,
}

/// A picker of the people a message can mention.
#[derive(Debug, Clone, Default)]
pub struct MentionPicker {
    /// Everyone on offer.
    people: Vec<Candidate>,
    /// What has been typed since the `@`.
    query: String,
    /// The people the query matches, best first.
    matches: Vec<usize>,
    /// Which of the matches the cursor is on.
    selected: usize,
}

impl MentionPicker {
    /// Builds a picker over the people.
    #[must_use]
    pub fn new(people: Vec<Candidate>) -> Self {
        let mut picker = Self {
            people,
            query: String::new(),
            matches: Vec::new(),
            selected: 0,
        };
        picker.refilter();
        picker
    }

    /// What has been typed since the `@`.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The people the query matches, best first.
    pub fn visible(&self) -> Vec<&Candidate> {
        self.matches
            .iter()
            .filter_map(|i| self.people.get(*i))
            .collect()
    }

    /// The person under the cursor.
    pub fn selected(&self) -> Option<&Candidate> {
        let index = *self.matches.get(self.selected)?;
        self.people.get(index)
    }

    /// Which of the matches the cursor is on.
    pub const fn cursor(&self) -> usize {
        self.selected
    }

    /// Apply a key.
    pub fn update(&mut self, key: KeyEvent) -> MentionAction {
        match key.code {
            KeyCode::Up => {
                self.move_by(-1);
                MentionAction::None
            }
            KeyCode::Down => {
                self.move_by(1);
                MentionAction::None
            }
            KeyCode::Enter => self.selected().map_or(MentionAction::None, |person| {
                MentionAction::Picked(person.clone())
            }),
            KeyCode::Esc => MentionAction::Cancelled,
            KeyCode::Backspace => {
                self.query.pop();
                self.refilter();
                MentionAction::None
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .contains(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.query.push(c);
                self.refilter();
                MentionAction::None
            }
            _ => MentionAction::None,
        }
    }

    /// Move the cursor, wrapping at the ends.
    fn move_by(&mut self, by: i32) {
        let count = i32::try_from(self.matches.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        let current = i32::try_from(self.selected).unwrap_or(0);
        self.selected = usize::try_from((current + by).rem_euclid(count)).unwrap_or(0);
    }

    /// Match the query against everyone, best first.
    fn refilter(&mut self) {
        let mut scored: Vec<(i32, usize)> = self
            .people
            .iter()
            .enumerate()
            .filter_map(|(i, person)| person.score(&self.query).map(|score| (score, i)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        self.matches = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(id: &str, name: &str, email: Option<&str>) -> Candidate {
        Candidate {
            draft: DraftMention {
                user_id: id.to_string(),
                name: name.to_string(),
            },
            email: email.map(str::to_string),
        }
    }

    fn people() -> Vec<Candidate> {
        vec![
            candidate("u1", "Steven Baker", Some("sbaker@smartofficesinc.com")),
            candidate("u2", "Bryel Smith", Some("bsmith@smartofficesinc.com")),
            candidate("u3", "Mars Frederick", None),
        ]
    }

    #[test]
    fn everyone_is_offered_to_begin_with() {
        let picker = MentionPicker::new(people());
        assert_eq!(picker.visible().len(), 3);
        assert_eq!(
            picker.selected().map(|c| c.draft.name.clone()),
            Some("Steven Baker".to_string())
        );
    }

    #[test]
    fn the_query_narrows_the_list() {
        let mut picker = MentionPicker::new(people());
        let _ = picker.update(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        let _ = picker.update(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        let names: Vec<String> = picker
            .visible()
            .iter()
            .map(|c| c.draft.name.clone())
            .collect();
        assert!(names.contains(&"Bryel Smith".to_string()), "{names:?}");
        assert!(!names.contains(&"Mars Frederick".to_string()), "{names:?}");
    }

    #[test]
    fn an_address_finds_the_person_too() {
        let mut picker = MentionPicker::new(people());
        for c in "sbaker".chars() {
            let _ = picker.update(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        let names: Vec<String> = picker
            .visible()
            .iter()
            .map(|c| c.draft.name.clone())
            .collect();
        assert!(names.contains(&"Steven Baker".to_string()), "{names:?}");
    }

    #[test]
    fn backspace_widens_the_list_again() {
        let mut picker = MentionPicker::new(people());
        let _ = picker.update(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        let _ = picker.update(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(picker.visible().len(), 3);
    }

    #[test]
    fn enter_picks_the_person_under_the_cursor() {
        let mut picker = MentionPicker::new(people());
        let _ = picker.update(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        let action = picker.update(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(
            action,
            MentionAction::Picked(candidate(
                "u2",
                "Bryel Smith",
                Some("bsmith@smartofficesinc.com")
            ))
        );
    }

    #[test]
    fn escape_gives_up() {
        let mut picker = MentionPicker::new(people());
        let action = picker.update(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(action, MentionAction::Cancelled);
    }

    #[test]
    fn the_cursor_wraps_at_the_ends() {
        let mut picker = MentionPicker::new(people());
        let _ = picker.update(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(picker.cursor(), 2);
        let _ = picker.update(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(picker.cursor(), 0);
    }
}
