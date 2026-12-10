use std::collections::HashMap;

use cornichon::domain::MenuAction;
use cornichon::prelude::{SelectMenu, ShortcutsModal, SlashMenu, Spinner};

use crate::api::chats::{Chat, ChatMessage};

/// Which pane keystrokes go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Chats,
    Messages,
    Compose,
}

/// A modal layer drawn on top of the main layout.
pub enum Overlay {
    None,
    /// The slash-command palette.
    Commands(SlashMenu),
    /// The chat picker.
    ChatPicker(SelectMenu),
    /// The keyboard shortcut sheet.
    Shortcuts(ShortcutsModal),
}

/// Everything the UI draws comes from here.
pub struct App {
    pub chats: Vec<Chat>,
    pub selected: usize,
    pub messages: Vec<ChatMessage>,
    pub compose: String,
    pub focus: Focus,
    pub status: String,
    pub error: Option<String>,
    pub presence: HashMap<String, String>,
    pub overlay: Overlay,
    pub spinner: Spinner,
    pub busy: bool,
    pub should_quit: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self {
            chats: Vec::new(),
            selected: 0,
            messages: Vec::new(),
            compose: String::new(),
            focus: Focus::Chats,
            status: "starting".to_string(),
            error: None,
            presence: HashMap::new(),
            overlay: Overlay::None,
            spinner: Spinner::builder().build(),
            busy: false,
            should_quit: false,
        }
    }

    pub const fn overlay_is_open(&self) -> bool {
        !matches!(self.overlay, Overlay::None)
    }

    pub fn selected_chat(&self) -> Option<&Chat> {
        self.chats.get(self.selected)
    }

    pub fn selected_chat_id(&self) -> Option<String> {
        self.selected_chat().map(|c| c.id.clone())
    }

    /// The presence of the chat's other participants, for the status bar.
    pub fn selected_presence(&self) -> Option<String> {
        let chat = self.selected_chat()?;
        chat.members
            .iter()
            .filter_map(|m| m.id.as_deref())
            .find_map(|id| self.presence.get(id))
            .cloned()
    }

    /// Move the chat selection up, stopping at the top.
    pub const fn select_previous(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move the chat selection down, stopping at the bottom.
    pub fn select_next(&mut self) {
        let last = self.chats.len().saturating_sub(1);
        self.selected = self.selected.saturating_add(1).min(last);
    }

    /// Apply a key to whichever modal is open.
    ///
    /// Returns the menu's action when the overlay consumed the key.
    pub fn handle_overlay_key(&mut self, event: crossterm::event::KeyEvent) -> Option<MenuAction> {
        let action = match &mut self.overlay {
            Overlay::None => return None,
            Overlay::Commands(menu) => menu.update(event),
            Overlay::ChatPicker(menu) => menu.update(event),
            Overlay::Shortcuts(modal) => modal.update(event),
        };
        match &action {
            MenuAction::Cancelled | MenuAction::Activated => {
                self.overlay = Overlay::None;
                None
            }
            MenuAction::None => None,
            MenuAction::Selected(_) => Some(action),
        }
    }
}
