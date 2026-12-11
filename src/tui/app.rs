use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use cornichon::domain::MenuAction;
use cornichon::prelude::{SelectMenu, SlashMenu};
use ratatui::layout::Rect;
use cornichon::adapters::ratatui::transition::EffectManager;

use cornichon::{ColorDepth, Density, Motion, Palette, TextEditor, ToastKind, ToastStack};

use crate::api::chats::Chat;
use crate::cache::{History, MessageCache};

/// Which pane keystrokes go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Chats,
    Messages,
    Compose,
}

impl Focus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Chats => "CHATS",
            Self::Messages => "MESSAGES",
            Self::Compose => "COMPOSE",
        }
    }
}

/// A modal layer drawn on top of the main layout.
pub enum Overlay {
    None,
    /// The slash-command palette.
    Commands(SlashMenu),
    /// The chat picker.
    ChatPicker(SelectMenu),
    /// The keyboard reference.
    Help,
}

/// A transition waiting for the next frame, where the area it covers is
/// known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    /// The interface appearing after the splash.
    Reveal,
    /// A different chat in the message pane.
    ChatSwitch,
    /// A modal opening.
    Overlay,
    /// A new palette.
    Theme,
    /// A message leaving the compose box.
    Sent,
}

/// A message on its way to Graph.
#[derive(Debug, Clone)]
pub struct Outgoing {
    pub id: u64,
    pub chat_id: String,
    pub text: String,
    pub queued: Instant,
}

/// How long a freshly arrived message glows.
pub const FRESH_GLOW: Duration = Duration::from_millis(1800);

/// How long the splash stays up at least, per motion level.
const fn splash_minimum(motion: Motion) -> Duration {
    match motion {
        Motion::Full => Duration::from_millis(2300),
        Motion::Reduced => Duration::from_millis(900),
        Motion::Off => Duration::ZERO,
    }
}

/// Everything the UI draws comes from here.
pub struct App {
    /// Chats and messages already loaded; the UI only ever reads these.
    pub cache: MessageCache,
    /// The signed-in person's user id, once known.
    pub me: Option<String>,
    /// The signed-in person's name, for the header.
    pub me_name: Option<String>,
    pub selected: usize,
    pub compose: TextEditor,
    pub focus: Focus,
    pub status: String,
    pub error: Option<String>,
    pub presence: HashMap<String, String>,
    pub overlay: Overlay,
    pub busy: bool,
    pub should_quit: bool,
    /// Rows scrolled up from the newest message; zero follows new ones.
    pub scroll: usize,
    /// The furthest `scroll` can go, as of the last draw.
    pub max_scroll: usize,
    /// How many rows the message pane showed at the last draw.
    pub page_rows: usize,
    /// Where the chat list was drawn, for mouse hits.
    pub chats_area: Rect,
    /// Chats whose newest page is being fetched.
    pub loading: HashSet<String>,
    /// Chats whose older history is being fetched.
    pub loading_older: HashSet<String>,
    /// When to fetch the selected chat, after the selection settles.
    pub pending_load: Option<Instant>,

    // ---- presentation --------------------------------------------------
    pub theme: Palette,
    pub motion: Motion,
    pub density: Density,
    pub depth: ColorDepth,
    /// The animation clock's zero.
    pub clock: Instant,
    /// When the last frame was drawn, for effect timing.
    pub last_frame: Instant,
    /// Running transitions.
    pub fx: EffectManager<&'static str>,
    /// Transitions to start on the next frame.
    pub cues: Vec<Cue>,
    /// When the splash opened, while it is up.
    pub splash: Option<Instant>,
    pub toasts: ToastStack,
    /// Messages that just arrived, and when.
    pub fresh: HashMap<String, Instant>,
    pub outbox: Vec<Outgoing>,
    next_outgoing: u64,
    /// The chat-list search, while it is open.
    pub filter: Option<String>,
    /// Whether keys go to the search box.
    pub filter_editing: bool,
    /// The first chat row on screen.
    pub sidebar_offset: usize,
    /// Where the first chat card was drawn, for clicks.
    pub sidebar_top: u16,
    /// Rows per chat card at the last draw.
    pub sidebar_item_height: u16,
    /// Where the message pane was drawn, for clicks.
    pub messages_area: Rect,
    /// Where the compose box was drawn, for clicks.
    pub compose_area: Rect,
    /// Whether the terminal window has focus.
    pub term_focused: bool,
    /// Links in the message pane at the last draw, newest last.
    pub links: Vec<String>,
    /// Messages that arrived below the view while scrolled up.
    pub new_below: usize,
    /// When chats last synced with Graph.
    pub last_sync: Option<Instant>,
    /// Where the unread run of the open chat starts.
    pub divider: Option<(String, DateTime<Utc>)>,
    /// Whether to raise desktop notifications through the terminal.
    pub notify: bool,
    /// Whether a live chat list has arrived this session.
    pub live: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new(MessageCache::new())
    }
}

impl App {
    pub fn new(cache: MessageCache) -> Self {
        let now = Instant::now();
        Self {
            me: cache.user_id.clone(),
            cache,
            me_name: None,
            selected: 0,
            compose: TextEditor::default(),
            focus: Focus::Chats,
            status: "starting".to_string(),
            error: None,
            presence: HashMap::new(),
            overlay: Overlay::None,
            busy: false,
            should_quit: false,
            scroll: 0,
            max_scroll: 0,
            page_rows: 0,
            chats_area: Rect::default(),
            loading: HashSet::new(),
            loading_older: HashSet::new(),
            pending_load: None,
            theme: crate::tui::theme::BOOMSLANG,
            motion: Motion::default(),
            density: Density::default(),
            depth: ColorDepth::TrueColor,
            clock: now,
            last_frame: now,
            fx: EffectManager::default(),
            cues: Vec::new(),
            splash: None,
            toasts: ToastStack::default(),
            fresh: HashMap::new(),
            outbox: Vec::new(),
            next_outgoing: 0,
            filter: None,
            filter_editing: false,
            sidebar_offset: 0,
            sidebar_top: 0,
            sidebar_item_height: 2,
            messages_area: Rect::default(),
            compose_area: Rect::default(),
            term_focused: true,
            links: Vec::new(),
            new_below: 0,
            last_sync: None,
            divider: None,
            notify: true,
            live: false,
        }
    }

    /// Seconds on the animation clock.
    pub fn t(&self) -> f32 {
        self.clock.elapsed().as_secs_f32()
    }

    pub const fn overlay_is_open(&self) -> bool {
        !matches!(self.overlay, Overlay::None)
    }

    // ---- chats ---------------------------------------------------------

    pub fn chats(&self) -> &[Chat] {
        &self.cache.chats
    }

    pub fn selected_chat(&self) -> Option<&Chat> {
        self.chats().get(self.selected)
    }

    pub fn selected_chat_id(&self) -> Option<String> {
        self.selected_chat().map(|c| c.id.clone())
    }

    pub fn selected_history(&self) -> Option<&History> {
        self.selected_chat()
            .and_then(|chat| self.cache.history(&chat.id))
    }

    /// The label for a chat, leaving yourself out.
    pub fn label(&self, chat: &Chat) -> String {
        chat.label_for(self.me.as_deref())
    }

    /// Whether the selected chat's newest page is on its way.
    pub fn selected_is_loading(&self) -> bool {
        self.selected_chat()
            .is_some_and(|chat| self.loading.contains(&chat.id))
    }

    /// Replace the chat list, newest activity first, keeping the same
    /// chat selected even when the order changed.
    pub fn set_chats(&mut self, mut chats: Vec<Chat>) {
        chats.sort_by_key(|c| std::cmp::Reverse(c.last_activity()));
        let current = self.selected_chat_id();
        self.cache.set_chats(chats);
        let found = current.and_then(|id| self.chats().iter().position(|c| c.id == id));
        match found {
            Some(index) => self.selected = index,
            None => {
                self.selected = self.selected.min(self.chats().len().saturating_sub(1));
                self.scroll = 0;
            }
        }
    }

    /// The presence label of the chat's other participant.
    pub fn selected_presence(&self) -> Option<String> {
        let chat = self.selected_chat()?;
        self.chat_presence(chat)
    }

    /// The presence of a chat's other participant, for one-on-one chats.
    pub fn chat_presence(&self, chat: &Chat) -> Option<String> {
        chat.members
            .iter()
            .filter_map(|m| m.user_id.as_deref())
            .filter(|id| Some(*id) != self.me.as_deref())
            .find_map(|id| self.presence.get(id))
            .cloned()
    }

    /// The signed-in person's own presence.
    pub fn my_presence(&self) -> Option<&String> {
        self.me.as_ref().and_then(|id| self.presence.get(id))
    }

    /// How many messages in a chat are new to you. A chat known to be
    /// unread without its history at hand counts as one.
    pub fn unread_count(&self, chat: &Chat) -> usize {
        if self.selected_chat().is_some_and(|c| c.id == chat.id) {
            return 0;
        }
        let me = self.me.as_deref();
        let seen = self.cache.seen(&chat.id);
        if !chat.is_unread(seen, me) {
            return 0;
        }
        let read = chat.viewpoint.as_ref().and_then(|v| v.last_read);
        let threshold = match (seen, read) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let counted = self.cache.history(&chat.id).map_or(0, |history| {
            history
                .messages
                .iter()
                .filter(|m| !m.is_event() && m.author_id() != me)
                .filter(|m| matches!((m.created_at, threshold), (Some(at), Some(t)) if at > t))
                .count()
        });
        counted.max(1)
    }

    /// Chats with something unread.
    pub fn unread_chats(&self) -> usize {
        self.chats()
            .iter()
            .filter(|c| self.unread_count(c) > 0)
            .count()
    }

    // ---- filtering and selection --------------------------------------

    /// Whether a chat matches the search: every word appears in its name
    /// or one of its members' names.
    pub fn matches_filter(&self, chat: &Chat) -> bool {
        let Some(filter) = self.filter.as_deref().filter(|f| !f.trim().is_empty()) else {
            return true;
        };
        let mut haystack = self.label(chat).to_lowercase();
        for member in &chat.members {
            if let Some(name) = &member.display_name {
                haystack.push(' ');
                haystack.push_str(&name.to_lowercase());
            }
        }
        filter
            .to_lowercase()
            .split_whitespace()
            .all(|word| haystack.contains(word))
    }

    /// The positions of the chats on show, in order.
    pub fn visible_chats(&self) -> Vec<usize> {
        self.chats()
            .iter()
            .enumerate()
            .filter(|(_, c)| self.matches_filter(c))
            .map(|(i, _)| i)
            .collect()
    }

    /// Select a chat by its position in the full list. Returns whether
    /// the selection moved.
    pub fn select(&mut self, index: usize) -> bool {
        let index = index.min(self.chats().len().saturating_sub(1));
        if index == self.selected {
            return false;
        }
        self.selected = index;
        self.on_selection_changed();
        true
    }

    /// Move through the visible chats by `step` rows.
    pub fn select_step(&mut self, step: isize) -> bool {
        let visible = self.visible_chats();
        if visible.is_empty() {
            return false;
        }
        let here = visible.iter().position(|i| *i == self.selected);
        let target = match here {
            Some(pos) => pos.saturating_add_signed(step).min(visible.len() - 1),
            None => 0,
        };
        visible
            .get(target)
            .copied()
            .is_some_and(|index| self.select(index))
    }

    /// Move the chat selection up, stopping at the top.
    pub fn select_previous(&mut self) -> bool {
        self.select_step(-1)
    }

    /// Move the chat selection down, stopping at the bottom.
    pub fn select_next(&mut self) -> bool {
        self.select_step(1)
    }

    pub fn select_first(&mut self) -> bool {
        self.visible_chats()
            .first()
            .copied()
            .is_some_and(|i| self.select(i))
    }

    pub fn select_last(&mut self) -> bool {
        self.visible_chats()
            .last()
            .copied()
            .is_some_and(|i| self.select(i))
    }

    /// Jump to the next chat with unread messages, wrapping round.
    pub fn select_next_unread(&mut self) -> bool {
        let count = self.chats().len();
        let target = (1..=count)
            .map(|step| (self.selected + step) % count.max(1))
            .find(|i| self.chats().get(*i).is_some_and(|c| self.unread_count(c) > 0));
        target.is_some_and(|i| self.select(i))
    }

    /// Reset what belongs to the previous chat and remember where the
    /// unread run of the new one starts.
    fn on_selection_changed(&mut self) {
        self.scroll = 0;
        self.new_below = 0;
        self.divider = None;
        if let Some(chat) = self.selected_chat().cloned() {
            let me = self.me.as_deref();
            let seen = self.cache.seen(&chat.id);
            if chat.is_unread(seen, me) {
                let read = chat.viewpoint.as_ref().and_then(|v| v.last_read);
                let from = match (seen, read) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                if let Some(from) = from {
                    self.divider = Some((chat.id.clone(), from));
                }
            }
            self.cache.mark_seen(&chat.id, Utc::now());
        }
        self.cue(Cue::ChatSwitch);
    }

    /// Mark the open chat as seen now.
    pub fn mark_selected_seen(&mut self) {
        if let Some(id) = self.selected_chat_id() {
            self.cache.mark_seen(&id, Utc::now());
        }
    }

    // ---- scrolling -----------------------------------------------------

    /// Scroll toward older messages. Returns whether the view is at the
    /// top, where older history should be fetched.
    pub fn scroll_up(&mut self, rows: usize) -> bool {
        let was_at_top = self.scroll >= self.max_scroll;
        self.scroll = self.scroll.saturating_add(rows).min(self.max_scroll);
        was_at_top || self.scroll >= self.max_scroll
    }

    /// Scroll toward newer messages.
    pub fn scroll_down(&mut self, rows: usize) {
        self.scroll = self.scroll.saturating_sub(rows);
        if self.scroll == 0 {
            self.new_below = 0;
        }
    }

    pub fn scroll_to_latest(&mut self) {
        self.scroll = 0;
        self.new_below = 0;
    }

    /// Rows a page key moves: the pane height, less a little overlap.
    pub fn page(&self) -> usize {
        self.page_rows.saturating_sub(2).max(1)
    }

    // ---- presentation --------------------------------------------------

    /// Queue a transition, when transitions are on.
    pub fn cue(&mut self, cue: Cue) {
        if self.motion.transitions() && !self.cues.contains(&cue) {
            self.cues.push(cue);
        }
    }

    /// Put up a toast, dropping the oldest when there are too many.
    pub fn toast(&mut self, kind: ToastKind, title: impl Into<String>, body: impl Into<String>) {
        self.toasts.push(kind, title, body, Instant::now());
    }

    /// Show an error in the status bar and as a toast.
    pub fn fail(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.toast(ToastKind::Error, "Something went wrong", message.clone());
        self.error = Some(message);
    }

    /// Switch palette.
    pub fn set_theme(&mut self, theme: Palette) {
        self.theme = theme;
        self.cue(Cue::Theme);
        self.toast(
            ToastKind::Info,
            format!("Theme · {}", theme.name),
            format!("{} — set ui.theme = \"{}\" to keep it", theme.tagline, theme.name),
        );
    }

    /// Queue a message for sending and show it straight away.
    pub fn enqueue(&mut self, chat_id: String, text: String) -> u64 {
        self.next_outgoing += 1;
        self.outbox.push(Outgoing {
            id: self.next_outgoing,
            chat_id,
            text,
            queued: Instant::now(),
        });
        self.cue(Cue::Sent);
        self.scroll_to_latest();
        self.next_outgoing
    }

    /// Take a message off the outbox, returning it.
    pub fn dequeue(&mut self, id: u64) -> Option<Outgoing> {
        let index = self.outbox.iter().position(|o| o.id == id)?;
        Some(self.outbox.remove(index))
    }

    /// Mark messages as just arrived, so they glow.
    pub fn freshen(&mut self, ids: impl IntoIterator<Item = String>) {
        if !self.motion.transitions() {
            return;
        }
        let now = Instant::now();
        for id in ids {
            self.fresh.insert(id, now);
        }
    }

    /// The glow left on a message, `0.0..=1.0`.
    pub fn glow(&self, id: &str) -> f32 {
        self.fresh
            .get(id)
            .map_or(0.0, |born| {
                1.0 - born.elapsed().as_secs_f32() / FRESH_GLOW.as_secs_f32()
            })
            .clamp(0.0, 1.0)
    }

    /// Open the splash screen.
    pub fn open_splash(&mut self) {
        if self.motion != Motion::Off {
            self.splash = Some(Instant::now());
        }
    }

    /// Whether the splash may close: something to show has arrived and it
    /// has been up long enough to be seen.
    pub fn splash_done(&self) -> bool {
        self.splash.is_none_or(|opened| {
            (self.live || !self.chats().is_empty())
                && opened.elapsed() >= splash_minimum(self.motion)
        })
    }

    /// Close the splash and reveal the interface.
    pub fn close_splash(&mut self) {
        if self.splash.take().is_some() {
            self.cue(Cue::Reveal);
        }
    }

    /// Drop finished toasts and glows.
    pub fn prune(&mut self) {
        let now = Instant::now();
        self.toasts.prune(now);
        self.fresh
            .retain(|_, born| now.saturating_duration_since(*born) < FRESH_GLOW);
    }

    /// Whether the next frame should come on a timer rather than wait for
    /// an event.
    pub fn animating(&self) -> bool {
        self.splash.is_some()
            || self.fx.is_running()
            || !self.cues.is_empty()
            || !self.toasts.is_empty()
            || !self.fresh.is_empty()
            || !self.outbox.is_empty()
            || self.selected_is_loading()
            || !self.loading_older.is_empty()
            || (self.motion.ambient() && self.term_focused)
    }

    /// Apply a key to whichever modal is open.
    ///
    /// Returns the menu's action when the overlay consumed the key.
    pub fn handle_overlay_key(&mut self, event: crossterm::event::KeyEvent) -> Option<MenuAction> {
        let action = match &mut self.overlay {
            Overlay::None => return None,
            Overlay::Help => {
                self.overlay = Overlay::None;
                return None;
            }
            Overlay::Commands(menu) => menu.update(event),
            Overlay::ChatPicker(menu) => menu.update(event),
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

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::api::chats::{ChatMember, ChatMessage, IdentitySet, User, Viewpoint};

    fn chat(id: &str) -> Chat {
        Chat {
            id: id.into(),
            topic: Some(id.into()),
            ..Chat::default()
        }
    }

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, hour, 0, 0)
            .single()
            .unwrap_or_default()
    }

    fn message_from(author: &str, hour: u32) -> ChatMessage {
        ChatMessage {
            id: format!("{author}-{hour}"),
            created_at: Some(at(hour)),
            kind: Some("message".into()),
            from: Some(IdentitySet {
                user: Some(User {
                    id: Some(author.into()),
                    display_name: Some(author.into()),
                    principal_name: None,
                }),
            }),
            ..ChatMessage::default()
        }
    }

    #[test]
    fn the_selection_follows_its_chat_when_the_list_reorders() {
        let mut app = App::default();
        app.set_chats(vec![chat("a"), chat("b"), chat("c")]);
        app.select(1);
        let id = app.selected_chat_id();
        app.set_chats(vec![chat("c"), chat("b"), chat("a")]);
        assert_eq!(app.selected_chat_id(), id);
    }

    #[test]
    fn chats_are_ordered_by_latest_activity() {
        let mut app = App::default();
        let mut old = chat("old");
        old.last_updated = Some(at(1));
        let mut new = chat("new");
        new.last_updated = Some(at(9));
        app.set_chats(vec![old, new]);
        assert_eq!(app.chats().first().map(|c| c.id.as_str()), Some("new"));
    }

    #[test]
    fn scrolling_stops_at_the_top_and_says_so() {
        let mut app = App {
            max_scroll: 10,
            ..App::default()
        };
        assert!(!app.scroll_up(4));
        assert!(app.scroll_up(100));
        assert_eq!(app.scroll, 10);
        app.scroll_down(3);
        assert_eq!(app.scroll, 7);
    }

    #[test]
    fn switching_chats_returns_to_the_newest_message() {
        let mut app = App::default();
        app.set_chats(vec![chat("a"), chat("b")]);
        app.scroll = 5;
        assert!(app.select_next());
        assert_eq!(app.scroll, 0);
        assert!(!app.select_next());
    }

    #[test]
    fn the_filter_narrows_and_navigation_follows_it() {
        let mut app = App::default();
        app.set_chats(vec![chat("alpha team"), chat("beta"), chat("alpha ops")]);
        app.filter = Some("ALPHA".into());
        assert_eq!(app.visible_chats().len(), 2);
        app.select_first();
        app.select_next();
        assert_eq!(app.selected_chat_id().as_deref(), Some("alpha ops"));
        assert!(!app.select_next());
    }

    #[test]
    fn the_filter_searches_member_names() {
        let mut app = App::default();
        let mut c = chat("x");
        c.topic = None;
        c.members.push(ChatMember {
            id: None,
            user_id: Some("u".into()),
            display_name: Some("Grace Hopper".into()),
            principal_name: None,
        });
        app.set_chats(vec![c, chat("y")]);
        app.filter = Some("hopper".into());
        assert_eq!(app.visible_chats().len(), 1);
    }

    #[test]
    fn unread_counts_messages_after_the_read_marker() {
        let mut app = App {
            me: Some("me".into()),
            ..App::default()
        };
        let mut busy = chat("busy");
        busy.last_updated = Some(at(12));
        busy.viewpoint = Some(Viewpoint {
            last_read: Some(at(9)),
        });
        let quiet = chat("quiet");
        app.set_chats(vec![quiet, busy.clone()]);
        let quiet_at = app.chats().iter().position(|c| c.id == "quiet").unwrap_or(0);
        app.selected = quiet_at;
        app.cache.merge_latest(
            "busy",
            crate::api::chats::MessagePage {
                messages: vec![
                    message_from("ada", 12),
                    message_from("me", 11),
                    message_from("ada", 10),
                    message_from("ada", 8),
                ],
                older: None,
            },
        );
        assert_eq!(app.unread_count(&busy), 2);
        assert_eq!(app.unread_chats(), 1);
    }

    #[test]
    fn opening_a_chat_clears_its_unread_and_leaves_a_divider() {
        let mut app = App::default();
        let mut busy = chat("busy");
        busy.last_updated = Some(at(12));
        busy.viewpoint = Some(Viewpoint {
            last_read: Some(at(9)),
        });
        app.set_chats(vec![busy.clone(), chat("other")]);
        app.selected = 1;
        assert!(app.select_next_unread());
        assert_eq!(app.selected_chat_id().as_deref(), Some("busy"));
        assert_eq!(app.divider, Some(("busy".to_string(), at(9))));
        assert_eq!(app.unread_count(&busy), 0);
    }

    #[test]
    fn toasts_are_capped_and_expire() {
        let mut app = App::default();
        for i in 0..10 {
            app.toast(ToastKind::Info, format!("t{i}"), "");
        }
        assert_eq!(app.toasts.len(), 4);
        assert_eq!(app.toasts.toasts().first().map(|t| t.title.as_str()), Some("t6"));
        for toast in app.toasts.toasts_mut() {
            toast.born = Instant::now()
                .checked_sub(Duration::from_secs(60))
                .unwrap_or(toast.born);
        }
        app.prune();
        assert!(app.toasts.is_empty());
    }

    #[test]
    fn the_outbox_round_trips() {
        let mut app = App::default();
        let id = app.enqueue("c".into(), "hi".into());
        assert_eq!(app.outbox.len(), 1);
        assert_eq!(app.dequeue(id).map(|o| o.text), Some("hi".into()));
        assert!(app.outbox.is_empty());
    }

    #[test]
    fn the_splash_waits_for_something_to_show() {
        let mut app = App {
            motion: Motion::Reduced,
            ..App::default()
        };
        app.splash = Some(
            Instant::now()
                .checked_sub(Duration::from_secs(5))
                .unwrap_or_else(Instant::now),
        );
        assert!(!app.splash_done());
        app.live = true;
        assert!(app.splash_done());
    }

    #[test]
    fn motion_off_queues_no_transitions() {
        let mut app = App {
            motion: Motion::Off,
            ..App::default()
        };
        app.cue(Cue::Theme);
        app.freshen(["m".to_string()]);
        assert!(app.cues.is_empty());
        assert!(app.fresh.is_empty());
        assert!(!app.animating());
    }
}
