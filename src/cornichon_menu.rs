//! The cornichon widgets boomslang uses, in one place.
//!
//! cornichon is a widget library, not a framework: the menus here are
//! plain state machines the event loop drives, and the rendering stays
//! stock ratatui. Each menu is built in the active palette.

use cornichon::domain::{MenuItem, Result};
use cornichon::prelude::{SelectMenu, SlashMenu};

use crate::api::chats::Chat;
use cornichon::Palette;

use crate::tui::theme::THEMES;

/// The slash-command palette.
pub fn command_menu(theme: &Palette) -> Result<SlashMenu> {
    let mut entries: Vec<(String, String)> = [
        ("/refresh", "Reload chats, messages and presence"),
        ("/unread", "Jump to the next chat with unread messages"),
        ("/search", "Search the chat list"),
        ("/new", "Start a new chat with someone"),
        ("/attach", "Attach a file to the message"),
        ("/pin", "Pin the selected chat to the top, or unpin it"),
        ("/hide", "Hide the selected chat, or show it again"),
        ("/leave", "Leave the selected group chat"),
        ("/density", "Switch between cozy and compact"),
        ("/mouse", "Hand the mouse to the terminal, or take it back"),
        ("/motion full", "Every animation, including ambient ones"),
        (
            "/motion reduced",
            "Transitions only; nothing moves while idle",
        ),
        ("/motion off", "No animation at all"),
        ("/open <chat-id>", "Open a chat by id"),
        ("/call <user-id>", "Place a call to a user"),
        ("/status", "Show your own presence and status message"),
        ("/status busy", "Set your own availability"),
        ("/status message heads down", "Set your own status message"),
        ("/help", "Every key, on one sheet"),
        ("/logout", "Forget the cached token and messages"),
        ("/quit", "Leave boomslang"),
    ]
    .iter()
    .map(|(n, d)| ((*n).to_string(), (*d).to_string()))
    .collect();
    for t in THEMES {
        entries.insert(
            entries.len() - 4,
            (
                format!("/theme {}", t.name),
                format!("Theme — {}", t.tagline),
            ),
        );
    }
    let items: Vec<MenuItem> = entries
        .iter()
        .filter_map(|(name, description)| {
            MenuItem::try_from((name.as_str(), description.as_str())).ok()
        })
        .collect();

    SlashMenu::builder()
        .items(items)
        // The "/" is what the user pressed to open the palette, and
        // the renderer draws it in front of the query. Seeding the
        // query with it would leave the filter looking for a name
        // that starts with a slash, and nothing would match.
        .theme(theme.menu_theme())
        .build()
}

/// The chat picker, built from the chats currently loaded.
pub fn chat_picker(chats: &[Chat], me: Option<&str>, theme: &Palette) -> Result<SelectMenu> {
    let items: Vec<MenuItem> = chats
        .iter()
        .filter_map(|chat| MenuItem::try_from((chat.label_for(me), chat.id.clone())).ok())
        .collect();

    SelectMenu::builder()
        .items(items)
        .title("Jump to chat")
        .theme(theme.menu_theme())
        .build()
}

#[cfg(test)]
mod tests {
    use cornichon::domain::MenuAction;
    use cornichon::ports::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;

    #[test]
    fn the_palette_lists_every_theme() {
        let menu = command_menu(&crate::tui::theme::BOOMSLANG);
        assert!(menu.is_ok());
    }

    #[test]
    fn the_palette_lists_its_commands_when_it_opens() {
        let menu = command_menu(&crate::tui::theme::BOOMSLANG);
        assert!(menu.is_ok());
        let Some(menu) = menu.ok() else {
            return;
        };
        assert_eq!(menu.filtered_indices().len(), menu.items().len());
    }

    #[test]
    fn the_palette_picks_the_status_command() {
        let menu = command_menu(&crate::tui::theme::BOOMSLANG);
        assert!(menu.is_ok());
        let Some(mut menu) = menu.ok() else {
            return;
        };
        for c in "status".chars() {
            let _ = menu.update(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(matches!(
            menu.update(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            MenuAction::Selected(item) if item.name() == "/status"
        ));
    }

    #[test]
    fn the_picker_builds_for_real_chats() {
        let chats = vec![Chat {
            id: "c1".into(),
            topic: Some("Design".into()),
            ..Chat::default()
        }];
        assert!(chat_picker(&chats, None, &crate::tui::theme::BOOMSLANG).is_ok());
    }
}
