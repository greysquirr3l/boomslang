//! The cornichon widgets boomslang uses, in one place.
//!
//! cornichon is a widget library, not a framework: the menus here are
//! plain state machines the event loop drives, and the rendering stays
//! stock ratatui.

use cornichon::domain::{MenuItem, Result};
use cornichon::prelude::{SelectMenu, ShortcutsGroup, ShortcutsItem, ShortcutsModal, SlashMenu};

use crate::api::chats::Chat;

/// The slash-command palette.
pub fn command_menu() -> Result<SlashMenu> {
    let items: Vec<MenuItem> = [
        ("/refresh", "Reload chats, messages and presence"),
        ("/open <chat-id>", "Open a chat by id"),
        ("/call <user-id>", "Place a call to a user"),
        ("/logout", "Forget the cached token"),
        ("/quit", "Leave boomslang"),
    ]
    .iter()
    .filter_map(|(name, description)| MenuItem::try_from((*name, *description)).ok())
    .collect();

    SlashMenu::builder().items(items).query("/").build()
}

/// The chat picker, built from the chats currently loaded.
pub fn chat_picker(chats: &[Chat]) -> Result<SelectMenu> {
    let items: Vec<MenuItem> = chats
        .iter()
        .filter_map(|chat| MenuItem::try_from((chat.label(), chat.id.clone())).ok())
        .collect();

    SelectMenu::builder()
        .items(items)
        .title("Jump to chat")
        .build()
}

/// The keyboard shortcut sheet.
pub fn shortcut_sheet() -> Result<ShortcutsModal> {
    let groups = vec![
        ShortcutsGroup::new(
            "global",
            "Global",
            vec![
                ShortcutsItem::new("Quit", "q / Ctrl+C"),
                ShortcutsItem::new("Command palette", "/"),
                ShortcutsItem::new("Jump to chat", "Ctrl+P"),
                ShortcutsItem::new("This sheet", "?"),
                ShortcutsItem::new("Reload", "r"),
            ],
        ),
        ShortcutsGroup::new(
            "panes",
            "Panes",
            vec![
                ShortcutsItem::new("Next pane", "Tab"),
                ShortcutsItem::new("Move selection", "Up / Down"),
                ShortcutsItem::new("Compose", "Enter"),
                ShortcutsItem::new("Leave compose", "Esc"),
            ],
        ),
    ];

    ShortcutsModal::builder().groups(groups).build()
}
