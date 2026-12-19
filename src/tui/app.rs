use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cornichon::adapters::ratatui::transition::EffectManager;
use cornichon::domain::MenuAction;
use cornichon::prelude::{SelectMenu, SlashMenu};
use jiff::Timestamp;
use ratatui::layout::Rect;

use cornichon::{ColorDepth, Density, Motion, Palette, TextEditor, ToastKind, ToastStack};

use crate::api::chats::{Chat, ChatMessage};
use crate::cache::{History, MessageCache, Older};
use crate::images;
use crate::mentions::DraftMention;
use crate::notify::Notifier;
use crate::tui::files::{Attachment, FileBrowser};
use crate::tui::fuzzy;
use crate::tui::mentions::{Candidate, MentionPicker};
use crate::tui::reactions::ReactionPicker;
use crate::tui::sidebar::SidebarHit;
use crate::tui::status::StatusPicker;

/// Extra score for a search word found in a chat's own name rather than
/// only among its members.
const LABEL_PREFERENCE: i32 = 4;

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
    /// The people a message can mention.
    Mentions(MentionPicker),
    /// The reactions a message can be given.
    Reactions(ReactionPicker),
    /// Your own presence and status message.
    Status(StatusPicker),
    /// The files to attach to a message.
    Files(FileBrowser),
    /// The keyboard reference.
    Help,
    /// A question to answer before something that cannot be undone.
    Confirm(Confirm),
}

/// What a confirmation is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirmed {
    /// Leave the chat with this id.
    Leave(String),
    /// Delete the message with this id from the chat with this id.
    Delete {
        /// The chat the message is in.
        chat_id: String,
        /// The message to delete.
        message_id: String,
    },
}

/// Who a message being written is for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Addressee {
    /// The chat that is open.
    #[default]
    Open,
    /// A chat that has to be made first, for this person.
    New {
        /// Who it is for, once one has been picked.
        to: Option<Recipient>,
    },
}

/// The person a new chat is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    /// Their user id, which is what Graph needs.
    pub user_id: String,
    /// Their name, as the app shows it.
    pub name: String,
}

/// A yes-or-no question. Only `y` says yes; anything that might be typed
/// by accident, Enter included, says no or nothing.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub title: String,
    pub detail: String,
    pub then: Confirmed,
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
    /// The message this one quotes, when it quotes one.
    pub quote: Option<String>,
    /// The files that go with it, when there are any.
    ///
    /// They are held here so that a message that could not be sent
    /// gives them back rather than losing them.
    pub attachments: Vec<Attachment>,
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

/// A link in the message pane, and the row of the screen it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The screen row the link sits on.
    pub row: u16,
    /// Where it points.
    pub href: String,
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
    /// The people the compose box mentions, waiting to be sent.
    pub compose_mentions: Vec<DraftMention>,
    /// The files that go with the message being written.
    pub attachments: Vec<Attachment>,
    /// The chat those files were chosen for.
    ///
    /// They belong to the conversation they were chosen in, so they
    /// are dropped when another chat is opened.
    pub staged_for: Option<String>,
    /// Who the message being written is for.
    pub addressee: Addressee,
    pub focus: Focus,
    pub status: String,
    pub error: Option<String>,
    pub presence: HashMap<String, String>,
    /// The signed-in person's own status message, the line under the
    /// name.
    pub my_status: Option<String>,
    /// The state the person last chose for themselves, so the
    /// application's presence session can be put again while the app
    /// runs.
    pub my_presence_state: Option<String>,
    /// When the presence session was last put.
    pub presence_asserted: Option<Instant>,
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
    /// Ids of the chats pinned to the top of the list.
    pub pinned: Vec<String>,
    /// Whether the pins changed since they were last written.
    pub pins_changed: bool,
    /// The sidebar sections that are folded away, by name.
    pub collapsed: Vec<String>,
    /// Whether the folded sections changed since they were last written.
    pub sections_changed: bool,
    /// The first chat row on screen.
    pub sidebar_offset: usize,
    /// Where each row of the list was drawn at the last frame, for
    /// clicks: the first row, how many rows, and what is there.
    pub sidebar_hits: Vec<(u16, u16, SidebarHit)>,
    /// In a channel, the thread picked with `[` and `]`, by its root post.
    /// What is written then replies in it; with none picked, it starts a
    /// new thread.
    pub selected_thread: Option<String>,
    /// Whether the message pane should scroll the picked thread into view
    /// at the next draw.
    pub reveal_thread: bool,
    /// The message the cursor is on, in the open chat.
    pub focused: Option<String>,
    /// Where each message of the open chat was drawn, by its id.
    ///
    /// The rows come from the last draw, so the cursor walks over the
    /// messages that are on screen.
    pub message_rows: Vec<(usize, String)>,
    /// Whether the pane should scroll the focused message into view at
    /// the next draw.
    pub reveal_focus: bool,
    /// The message the reply being written quotes, if any.
    pub quote: Option<String>,
    /// Where the message pane was drawn, for clicks.
    pub messages_area: Rect,
    /// Where the compose box was drawn, for clicks.
    pub compose_area: Rect,
    /// Where the presence was drawn, for clicks.
    ///
    /// Clicking it opens the picker that sets the presence and the
    /// status message.
    pub presence_area: Rect,
    /// Where each state of the status picker was drawn, and what it is.
    ///
    /// A click on one of them chooses that state.
    pub status_rows: Vec<(Rect, &'static str)>,
    /// Where each entry of the file browser was drawn, and which row of
    /// the browser it is.
    ///
    /// A click on one of them picks the file.
    pub file_rows: Vec<(Rect, usize)>,
    /// Whether the terminal window has focus.
    pub term_focused: bool,
    /// Whether the app holds the mouse. When it does not, the terminal
    /// is free to select and copy text.
    pub mouse: bool,
    /// Whether the delta query is still worth asking.
    ///
    /// It is an application-only query, and a registration without the
    /// permission is refused every time; once it has been refused the
    /// chat's own page is fetched instead.
    pub delta_works: bool,
    /// Links in the message pane at the last draw, newest last.
    pub links: Vec<Link>,
    /// Messages that arrived below the view while scrolled up.
    pub new_below: usize,
    /// When chats last synced with Graph.
    pub last_sync: Option<Instant>,
    /// Where the unread run of the open chat starts.
    pub divider: Option<(String, Timestamp)>,
    /// The pictures already fetched, by the url they came from.
    pub images: images::Cache,
    /// The pictures being fetched, so they are not fetched twice.
    pub image_loading: HashSet<String>,
    /// The pictures that could not be fetched, so they are not tried
    /// again and again.
    pub image_failed: HashSet<String>,
    /// The chat and message count the pictures were last looked for in.
    pub image_scan: Option<(String, usize)>,
    /// Where notifications go, and whether they are wanted at all.
    pub notifier: Notifier,
    /// Whether a live chat list has arrived this session.
    pub live: bool,
    /// How pictures are drawn.
    pub picture_mode: images::Pictures,
    /// What the blocks of a picture are drawn with.
    pub picture_style: images::PictureStyle,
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
            compose_mentions: Vec::new(),
            attachments: Vec::new(),
            staged_for: None,
            addressee: Addressee::default(),
            focus: Focus::Chats,
            status: "starting".to_string(),
            error: None,
            presence: HashMap::new(),
            my_status: None,
            my_presence_state: None,
            presence_asserted: None,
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
            pinned: Vec::new(),
            pins_changed: false,
            collapsed: Vec::new(),
            sections_changed: false,
            images: images::Cache::default(),
            image_loading: HashSet::new(),
            image_failed: HashSet::new(),
            image_scan: None,
            picture_mode: images::Pictures::Both,
            picture_style: images::PictureStyle::Quadrant,
            sidebar_offset: 0,
            sidebar_hits: Vec::new(),
            selected_thread: None,
            reveal_thread: false,
            focused: None,
            message_rows: Vec::new(),
            reveal_focus: false,
            quote: None,
            messages_area: Rect::default(),
            compose_area: Rect::default(),
            presence_area: Rect::default(),
            status_rows: Vec::new(),
            file_rows: Vec::new(),
            term_focused: true,
            mouse: true,
            delta_works: true,
            links: Vec::new(),
            new_below: 0,
            last_sync: None,
            divider: None,
            notifier: Notifier::default(),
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

    /// The tenant the signed-in person belongs to, as the chats that
    /// list them say.
    ///
    /// A meeting chat does not always list its people, so the tenant
    /// has to be found somewhere else; every other chat the person is
    /// in knows it.
    pub fn my_tenant(&self) -> Option<&str> {
        let me = self.me.as_deref()?;
        self.chats().iter().find_map(|chat| chat.member_tenant(me))
    }

    pub fn selected_chat(&self) -> Option<&Chat> {
        self.chats().get(self.selected)
    }

    pub fn selected_chat_id(&self) -> Option<String> {
        self.selected_chat().map(|c| c.id.clone())
    }

    /// The link on a screen row of the message pane, if there is one.
    pub fn link_at(&self, row: u16) -> Option<&str> {
        self.links
            .iter()
            .find(|link| link.row == row)
            .map(|link| link.href.as_str())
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
        if let Some(index) = found {
            self.selected = index;
        } else {
            self.selected = self.selected.min(self.chats().len().saturating_sub(1));
            self.scroll = 0;
        }
        if !self.visible_chats().contains(&self.selected) {
            self.select_first();
        }
    }

    /// Put a mention into the compose box, and remember it for the send.
    ///
    /// The compose box holds plain text, so the person is remembered
    /// beside it: on the way out the text becomes a real mention.
    pub fn insert_mention(&mut self, person: DraftMention) {
        self.compose.insert_str(&person.text());
        self.compose_mentions.push(person);
    }

    /// Whether a message is being written for a chat that does not
    /// exist yet.
    pub const fn is_new_chat(&self) -> bool {
        matches!(self.addressee, Addressee::New { to: _ })
    }

    /// The person a new chat is for, once one has been picked.
    pub const fn recipient(&self) -> Option<&Recipient> {
        match &self.addressee {
            Addressee::Open => None,
            Addressee::New { to } => to.as_ref(),
        }
    }

    /// Start writing a chat that does not exist yet.
    pub fn start_new_chat(&mut self) {
        self.addressee = Addressee::New { to: None };
    }

    /// Say who the new chat is for.
    pub fn set_recipient(&mut self, person: &Candidate) {
        self.addressee = Addressee::New {
            to: Some(Recipient {
                user_id: person.draft.user_id.clone(),
                name: person.draft.name.clone(),
            }),
        };
    }

    /// Stop writing a new chat; the open one takes over again.
    pub fn cancel_new_chat(&mut self) {
        self.addressee = Addressee::Open;
    }

    /// Forget who the new chat was for, so another can be picked.
    pub fn clear_recipient(&mut self) {
        self.addressee = Addressee::New { to: None };
    }

    /// Add a chat that was just made, and select it.
    ///
    /// It goes to the top of the list: it is the newest thing there.
    pub fn add_chat(&mut self, chat: &Chat) {
        let mut chat = chat.clone();
        chat.last_updated = Some(Timestamp::now());
        self.cache.add_chat(chat);
        self.selected = 0;
        self.on_selection_changed();
    }

    /// Everyone the signed-in person already talks to, newest chat
    /// first.
    ///
    /// These are the people a new chat can be started with: the chats
    /// already name them. The directory could say more, but that needs a
    /// permission an administrator has to grant.
    pub fn contacts(&self) -> Vec<Candidate> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut people = Vec::new();
        for chat in self.chats() {
            for member in &chat.members {
                let Some(user_id) = member.user_id.clone() else {
                    continue;
                };
                let Some(name) = member.display_name.clone() else {
                    continue;
                };
                if self.me.as_deref() == Some(user_id.as_str()) || !seen.insert(user_id.clone()) {
                    continue;
                }
                people.push(Candidate {
                    draft: DraftMention { user_id, name },
                    email: member.email.clone(),
                });
            }
        }
        people
    }

    /// Hide a chat or show it again, here; Graph is told separately. When
    /// the selected chat leaves the list, the one below it is selected.
    pub fn set_hidden(&mut self, chat_id: &str, hidden: bool) {
        let before = self.visible_chats();
        if self.cache.set_hidden(chat_id, hidden) {
            self.reselect_after_change(&before);
        }
    }

    /// Forget a chat that was left, and its pin. Returns whether a pin
    /// went with it. When it was the selected chat, the one below it is
    /// selected.
    pub fn remove_chat(&mut self, chat_id: &str) -> bool {
        let place = self
            .visible_chats()
            .iter()
            .position(|i| self.chats().get(*i).is_some_and(|c| c.id == chat_id));
        let current = self.selected_chat_id();
        self.cache.remove_chat(chat_id);
        let pins = self.pinned.len();
        self.pinned.retain(|id| id != chat_id);
        self.pins_changed |= self.pinned.len() != pins;

        if current.as_deref() == Some(chat_id) {
            // Positions shifted, so the index may be the same while the
            // chat is not: reset by hand rather than through `select`.
            let after = self.visible_chats();
            let next = place.and_then(|p| after.get(p).or_else(|| after.last()));
            self.selected = next.copied().unwrap_or(0);
            self.on_selection_changed();
        } else if let Some(index) =
            current.and_then(|id| self.chats().iter().position(|c| c.id == id))
        {
            self.selected = index;
        }
        self.pinned.len() != pins
    }

    /// After the list changed under the selection, keep it on a chat that
    /// is still shown: the one that took its place, else the last one.
    fn reselect_after_change(&mut self, before: &[usize]) {
        let after = self.visible_chats();
        if after.contains(&self.selected) {
            return;
        }
        let place = before.iter().position(|i| *i == self.selected).unwrap_or(0);
        let next = after.get(place).or_else(|| after.last()).copied();
        if let Some(index) = next {
            self.select(index);
        }
    }

    /// Close the search and keep the selection on a chat that is shown.
    pub fn clear_filter(&mut self) {
        self.filter = None;
        self.filter_editing = false;
        if !self.visible_chats().contains(&self.selected) {
            self.select_first();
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
        if chat.is_hidden() || self.selected_chat().is_some_and(|c| c.id == chat.id) {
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

    /// The search words, when there is a search.
    fn filter_words(&self) -> Option<Vec<&str>> {
        let words: Vec<&str> = self.filter.as_deref()?.split_whitespace().collect();
        (!words.is_empty()).then_some(words)
    }

    /// How well a chat fits the search, or `None` when it does not. Each
    /// word must fuzzily match the chat's name or one of its members'
    /// names; a match in the name counts for a little more.
    pub fn filter_score(&self, chat: &Chat) -> Option<i32> {
        let Some(words) = self.filter_words() else {
            return Some(0);
        };
        let label = self.label(chat);
        words.iter().try_fold(0, |total, word| {
            let in_label = fuzzy::score(word, &label).map(|m| m.score + LABEL_PREFERENCE);
            let team = chat.channel.as_ref().map(|c| c.team_name.as_str());
            let in_members = chat
                .members
                .iter()
                .filter_map(|m| m.display_name.as_deref())
                .chain(team)
                .filter_map(|name| fuzzy::score(word, name).map(|m| m.score))
                .max();
            in_label.max(in_members).map(|s| total + s)
        })
    }

    /// Whether a chat matches the search.
    pub fn matches_filter(&self, chat: &Chat) -> bool {
        self.filter_score(chat).is_some()
    }

    /// The characters of a chat's label that the search matched, as
    /// character positions, for highlighting.
    pub fn filter_highlights(&self, chat: &Chat) -> Vec<usize> {
        let Some(words) = self.filter_words() else {
            return Vec::new();
        };
        let label = self.label(chat);
        let mut positions: Vec<usize> = words
            .iter()
            .filter_map(|word| fuzzy::score(word, &label))
            .flat_map(|m| m.positions)
            .collect();
        positions.sort_unstable();
        positions.dedup();
        positions
    }

    /// The positions of the chats on show, in order: pinned entries, then
    /// chats newest activity first, then each team's channels. While
    /// searching, chats then channels, each best match first, and a pin
    /// only breaks ties. Hidden chats are left out, except from a search,
    /// so they can be found again.
    /// The chats the list could show: not hidden, and matching the
    /// search.
    ///
    /// The folded sections are in here as well, so that their headings
    /// stay on screen; [`visible_chats`](Self::visible_chats) is what the
    /// list actually shows.
    pub fn matching_chats(&self) -> Vec<usize> {
        let searching = self.filter_words().is_some();
        let mut scored: Vec<(usize, i32, bool, bool)> = self
            .chats()
            .iter()
            .enumerate()
            .filter(|(_, c)| searching || !c.is_hidden())
            .filter_map(|(i, c)| {
                self.filter_score(c)
                    .map(|s| (i, s, self.is_pinned(c), c.is_channel()))
            })
            .collect();
        // Stable, so equal keys keep the recency order for chats and the
        // team-then-channel order for channels.
        if searching {
            scored.sort_by_key(|&(_, score, pinned, channel)| {
                (channel, std::cmp::Reverse(score), !pinned)
            });
        } else {
            scored.sort_by_key(|&(_, _, pinned, channel)| (!pinned, channel));
        }
        scored.into_iter().map(|(i, _, _, _)| i).collect()
    }

    /// The chats the list shows: the matching ones, less the sections
    /// that are folded away.
    pub fn visible_chats(&self) -> Vec<usize> {
        let matching = self.matching_chats();
        if self.collapsed.is_empty() {
            return matching;
        }
        matching
            .into_iter()
            .filter(|&i| {
                self.chats()
                    .get(i)
                    .is_some_and(|c| !self.is_collapsed(&self.section(c)))
            })
            .collect()
    }

    /// Whether a sidebar section is folded away.
    pub fn is_collapsed(&self, section: &str) -> bool {
        self.collapsed.iter().any(|name| name == section)
    }

    /// Fold a sidebar section away, or open it again. Returns whether it
    /// is folded now.
    pub fn toggle_collapse(&mut self, section: &str) -> bool {
        let folded = !self.is_collapsed(section);
        if folded {
            if !self.collapsed.iter().any(|name| name == section) {
                self.collapsed.push(section.to_string());
            }
        } else {
            self.collapsed.retain(|name| name != section);
        }
        self.sections_changed = true;
        folded
    }

    /// The heading of the sidebar section a chat sits in.
    pub fn section(&self, chat: &Chat) -> String {
        let searching = self.filter_words().is_some();
        match &chat.channel {
            _ if !searching && self.is_pinned(chat) => "Pinned".to_string(),
            Some(_) if searching => "Channels".to_string(),
            Some(channel) => channel.team_name.clone(),
            None => "Chats".to_string(),
        }
    }

    /// Replace the chats, keeping the channels.
    pub fn set_chat_list(&mut self, chats: Vec<Chat>) {
        let channels = self.chats().iter().filter(|c| c.is_channel()).cloned();
        let mut all: Vec<Chat> = chats.into_iter().filter(|c| !c.is_channel()).collect();
        all.extend(channels);
        self.set_chats(all);
    }

    /// Replace the channels, keeping the chats.
    pub fn set_channel_list(&mut self, channels: Vec<Chat>) {
        let mut all: Vec<Chat> = self
            .chats()
            .iter()
            .filter(|c| !c.is_channel())
            .cloned()
            .collect();
        all.extend(channels.into_iter().filter(Chat::is_channel));
        self.set_chats(all);
    }

    /// Move the thread pick in a channel by `step`: `-1` toward older
    /// threads, `1` toward newer. With nothing picked, `-1` picks the
    /// newest. Returns whether the pick moved.
    pub fn select_thread(&mut self, step: isize) -> bool {
        let roots: Vec<String> = self.selected_history().map_or_else(Vec::new, |h| {
            h.messages
                .iter()
                .filter(|m| !m.is_event())
                .map(|m| m.id.clone())
                .collect()
        });
        let here = self
            .selected_thread
            .as_ref()
            .and_then(|id| roots.iter().position(|r| r == id));
        let target = match here {
            Some(at) => at.checked_add_signed(step).and_then(|t| roots.get(t)),
            None if step < 0 => roots.last(),
            None => None,
        };
        let Some(target) = target.cloned() else {
            return false;
        };
        self.selected_thread = Some(target);
        self.reveal_thread = true;
        true
    }

    pub fn is_pinned(&self, chat: &Chat) -> bool {
        self.pinned.contains(&chat.id)
    }

    /// Pin the selected chat, or unpin it. Returns whether it is now
    /// pinned, or `None` when no chat is selected.
    pub fn toggle_pin(&mut self) -> Option<bool> {
        let id = self.selected_chat_id()?;
        let pinned = if let Some(at) = self.pinned.iter().position(|p| *p == id) {
            self.pinned.remove(at);
            false
        } else {
            self.pinned.push(id);
            true
        };
        self.pins_changed = true;
        // The chat moved; bring the list round to it.
        self.sidebar_offset = 0;
        Some(pinned)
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
        let last = visible.len().saturating_sub(1);
        let target = here.map_or(0, |pos| pos.saturating_add_signed(step).min(last));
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
            .find(|i| {
                self.chats()
                    .get(*i)
                    .is_some_and(|c| self.unread_count(c) > 0)
            });
        target.is_some_and(|i| self.select(i))
    }

    /// Reset what belongs to the previous chat and remember where the
    /// unread run of the new one starts.
    fn on_selection_changed(&mut self) {
        self.scroll = 0;
        self.new_below = 0;
        self.divider = None;
        self.selected_thread = None;
        // The files that were chosen belong to the chat they were
        // chosen in, so they go when another chat is opened.
        if let Some(staged) = self.staged_for.clone()
            && self.selected_chat_id().as_deref() != Some(staged.as_str())
        {
            self.attachments.clear();
            self.staged_for = None;
            self.toast(
                ToastKind::Info,
                "Files dropped",
                "they were for the chat you left",
            );
        }
        // The cursor and the quote belong to the chat that was open.
        self.focused = None;
        self.message_rows.clear();
        self.reveal_focus = false;
        self.quote = None;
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
            self.cache.mark_seen(&chat.id, Timestamp::now());
        }
        self.cue(Cue::ChatSwitch);
    }

    /// Mark the open chat as seen now.
    pub fn mark_selected_seen(&mut self) {
        if let Some(id) = self.selected_chat_id() {
            self.cache.mark_seen(&id, Timestamp::now());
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
    pub const fn scroll_down(&mut self, rows: usize) {
        self.scroll = self.scroll.saturating_sub(rows);
        if self.scroll == 0 {
            self.new_below = 0;
        }
    }

    pub const fn scroll_to_latest(&mut self) {
        self.scroll = 0;
        self.new_below = 0;
    }

    /// Rows a page key moves: the pane height, less a little overlap.
    pub fn page(&self) -> usize {
        self.page_rows.saturating_sub(2).max(1)
    }

    // ---- the message cursor --------------------------------------------

    /// Move the cursor to the message before or after the one it is on.
    ///
    /// The rows come from the last draw, so the cursor walks over the
    /// messages that were on screen. A negative step goes back in time.
    pub fn focus_step(&mut self, step: isize) -> bool {
        if self.message_rows.is_empty() {
            return false;
        }
        let here = self
            .focused
            .as_deref()
            .and_then(|id| self.message_rows.iter().position(|(_, held)| held == id));
        let index = match here {
            Some(index) => {
                let moved = isize::try_from(index).unwrap_or(0).saturating_add(step);
                usize::try_from(moved)
                    .unwrap_or(0)
                    .min(self.message_rows.len().saturating_sub(1))
            }
            None => {
                if step < 0 {
                    self.message_rows.len().saturating_sub(1)
                } else {
                    0
                }
            }
        };
        self.focus_on(index)
    }

    /// Put the cursor on the newest or the oldest message.
    pub fn focus_edge(&mut self, newest: bool) -> bool {
        if self.message_rows.is_empty() {
            return false;
        }
        let index = if newest {
            self.message_rows.len().saturating_sub(1)
        } else {
            0
        };
        self.focus_on(index)
    }

    /// Put the cursor on the message at this row of the last draw.
    fn focus_on(&mut self, index: usize) -> bool {
        let Some((_, id)) = self.message_rows.get(index) else {
            return false;
        };
        if self.focused.as_deref() == Some(id.as_str()) {
            return false;
        }
        self.focused = Some(id.clone());
        self.reveal_focus = true;
        true
    }

    /// Whether the cursor is on the oldest message held, and more
    /// history is waiting behind it.
    pub fn at_oldest_message(&self) -> bool {
        let Some(id) = self.focused.as_deref() else {
            return false;
        };
        let Some(chat) = self.selected_chat() else {
            return false;
        };
        let Some(history) = self.cache.history(&chat.id) else {
            return false;
        };
        if !matches!(history.older, Older::More(_)) {
            return false;
        }
        history
            .messages
            .first()
            .is_some_and(|message| message.id == id)
    }

    /// The message the cursor is on, in the open chat.
    pub fn focused_message(&self) -> Option<&ChatMessage> {
        let id = self.focused.as_deref()?;
        self.message_with_id(id)
    }

    /// The message the reply being written quotes.
    pub fn quoted_message(&self) -> Option<&ChatMessage> {
        let id = self.quote.as_deref()?;
        self.message_with_id(id)
    }

    /// The message with this id, in the open chat or in one of its
    /// threads.
    fn message_with_id(&self, id: &str) -> Option<&ChatMessage> {
        let chat = self.selected_chat()?;
        let history = self.cache.history(&chat.id)?;
        history
            .messages
            .iter()
            .find(|message| message.id == id)
            .or_else(|| {
                history
                    .messages
                    .iter()
                    .find_map(|post| post.replies.iter().find(|reply| reply.id == id))
            })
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
    ///
    /// The choice is kept in the cache, so the next run starts in it.
    pub fn set_theme(&mut self, theme: Palette) {
        self.theme = theme;
        self.cache.set_theme(theme.name);
        self.cue(Cue::Theme);
        self.toast(
            ToastKind::Info,
            format!("Theme · {}", theme.name),
            format!("{} — kept for next time", theme.tagline),
        );
    }

    /// Queue a message for sending and show it straight away.
    pub fn enqueue(&mut self, chat_id: String, text: String) -> u64 {
        self.enqueue_quoting(chat_id, text, None)
    }

    /// Queue a message that quotes another one, and show it straight
    /// away.
    pub fn enqueue_quoting(&mut self, chat_id: String, text: String, quote: Option<String>) -> u64 {
        self.next_outgoing += 1;
        self.outbox.push(Outgoing {
            id: self.next_outgoing,
            chat_id,
            text,
            queued: Instant::now(),
            quote,
            attachments: Vec::new(),
        });
        self.cue(Cue::Sent);
        self.scroll_to_latest();
        self.next_outgoing
    }

    /// Queue a message that carries files, and show it straight away.
    pub fn enqueue_files(
        &mut self,
        chat_id: String,
        text: String,
        attachments: Vec<Attachment>,
    ) -> u64 {
        self.next_outgoing += 1;
        self.outbox.push(Outgoing {
            id: self.next_outgoing,
            chat_id,
            text,
            queued: Instant::now(),
            quote: None,
            attachments,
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

    /// Put files on the list of what goes with the message.
    ///
    /// A file that is already on the list is not put on it twice.
    pub fn stage(&mut self, paths: &[PathBuf]) {
        for path in paths {
            let Some(name) = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            if self.attachments.iter().any(|file| file.path == *path) {
                continue;
            }
            let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
            self.attachments.push(Attachment {
                name,
                path: path.clone(),
                size,
            });
        }
        if !self.attachments.is_empty() {
            self.staged_for = self.selected_chat_id();
        }
    }

    /// Take the last file off the list, and say whether there was one.
    pub fn unstage_last(&mut self) -> bool {
        let removed = self.attachments.pop().is_some();
        if self.attachments.is_empty() {
            self.staged_for = None;
        }
        removed
    }

    /// The rows under the title that say what the message is: who it
    /// is for, what it answers, and the files that go with it.
    #[must_use]
    pub fn note_rows(&self) -> usize {
        usize::from(self.is_new_chat())
            + usize::from(self.quote.is_some())
            + usize::from(!self.attachments.is_empty())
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
            // A confirmation is answered in the key handler, which knows
            // what to do next.
            Overlay::None
            | Overlay::Confirm(_)
            | Overlay::Mentions(_)
            | Overlay::Reactions(_)
            | Overlay::Status(_)
            | Overlay::Files(_) => {
                return None;
            }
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
    use jiff::{civil, tz::TimeZone};

    use super::*;
    use crate::api::chats::{ChatMember, ChatMessage, IdentitySet, User, Viewpoint};

    fn chat(id: &str) -> Chat {
        Chat {
            id: id.into(),
            topic: Some(id.into()),
            ..Chat::default()
        }
    }

    fn member(id: &str, name: &str, email: Option<&str>) -> ChatMember {
        ChatMember {
            id: None,
            user_id: Some(id.into()),
            display_name: Some(name.into()),
            email: email.map(str::to_string),
            tenant_id: None,
        }
    }

    #[test]
    fn the_contacts_are_the_people_the_chats_name() {
        let mut app = App {
            me: Some("me".to_string()),
            ..App::default()
        };
        let mut first = chat("a");
        first.members = vec![
            member("me", "Nick Campbell", None),
            member("u1", "Steven Baker", Some("sbaker@smartofficesinc.com")),
        ];
        let mut second = chat("b");
        second.members = vec![
            member("u1", "Steven Baker", Some("sbaker@smartofficesinc.com")),
            member("u2", "Bryel Smith", None),
        ];
        app.set_chats(vec![first, second]);

        // Nobody twice, and nobody who is me.
        let names: Vec<String> = app
            .contacts()
            .iter()
            .map(|c| c.draft.name.clone())
            .collect();
        assert_eq!(
            names,
            vec!["Steven Baker".to_string(), "Bryel Smith".to_string()]
        );
    }

    #[test]
    fn a_new_chat_waits_for_someone_to_be_picked() {
        let mut app = App::default();
        assert!(!app.is_new_chat());

        app.start_new_chat();
        assert!(app.is_new_chat());
        assert!(app.recipient().is_none());

        app.set_recipient(&Candidate {
            draft: DraftMention {
                user_id: "u1".to_string(),
                name: "Steven Baker".to_string(),
            },
            email: None,
        });
        assert_eq!(
            app.recipient().map(|r| r.name.clone()),
            Some("Steven Baker".to_string())
        );

        // The backspace on an empty message forgets who it was for.
        app.clear_recipient();
        assert!(app.recipient().is_none());
        assert!(app.is_new_chat());

        app.cancel_new_chat();
        assert!(!app.is_new_chat());
    }

    #[test]
    fn a_folded_section_leaves_the_list_but_stays_in_it() {
        let mut app = App::default();
        app.set_chats(vec![chat("a"), chat("b")]);
        assert_eq!(app.visible_chats().len(), 2);

        // Folding a section takes its chats off the list.
        assert!(app.toggle_collapse("Chats"));
        assert!(app.is_collapsed("Chats"));
        assert_eq!(app.visible_chats().len(), 0);
        // The chats are still there, so the heading stays on screen.
        assert_eq!(app.matching_chats().len(), 2);

        // And again to open it.
        assert!(!app.toggle_collapse("Chats"));
        assert!(!app.is_collapsed("Chats"));
        assert_eq!(app.visible_chats().len(), 2);
    }

    fn at(hour: u32) -> Timestamp {
        civil::date(2026, 12, 10)
            .at(i8::try_from(hour).unwrap_or(0), 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map_or_else(|_| Timestamp::UNIX_EPOCH, |z| z.timestamp())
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
    fn the_cursor_walks_over_the_messages() {
        let mut app = App::default();
        app.set_chats(vec![chat("c")]);
        app.message_rows = vec![
            (0, "one".to_string()),
            (4, "two".to_string()),
            (8, "three".to_string()),
        ];
        assert!(app.focus_step(1));
        assert_eq!(app.focused.as_deref(), Some("one"));
        assert!(app.focus_step(1));
        assert_eq!(app.focused.as_deref(), Some("two"));
        assert!(app.focus_step(1));
        assert_eq!(app.focused.as_deref(), Some("three"));
        // Past the ends, the cursor stays where it is.
        assert!(!app.focus_step(1));
        assert_eq!(app.focused.as_deref(), Some("three"));
        assert!(app.focus_step(-1));
        assert_eq!(app.focused.as_deref(), Some("two"));
        assert!(app.focus_step(-1));
        assert_eq!(app.focused.as_deref(), Some("one"));
        assert!(!app.focus_step(-1));
        assert_eq!(app.focused.as_deref(), Some("one"));
    }

    #[test]
    fn the_cursor_jumps_to_the_oldest_and_the_newest() {
        let mut app = App::default();
        app.set_chats(vec![chat("c")]);
        app.message_rows = vec![
            (0, "one".to_string()),
            (4, "two".to_string()),
            (8, "three".to_string()),
        ];
        assert!(app.focus_edge(false));
        assert_eq!(app.focused.as_deref(), Some("one"));
        assert!(app.focus_edge(true));
        assert_eq!(app.focused.as_deref(), Some("three"));
    }

    #[test]
    fn the_oldest_message_asks_for_more_history() {
        let mut app = App::default();
        app.set_chats(vec![chat("c")]);
        app.cache.merge_latest(
            "c",
            crate::api::chats::MessagePage {
                messages: vec![message_from("ada", 12), message_from("me", 11)],
                older: Some("more".into()),
            },
        );
        app.message_rows = vec![(0, "me-11".to_string()), (4, "ada-12".to_string())];
        assert!(app.focus_edge(false));
        assert!(app.at_oldest_message());
        // The newest message is not the oldest one.
        assert!(app.focus_edge(true));
        assert!(!app.at_oldest_message());
    }

    #[test]
    fn another_chat_takes_the_cursor_with_it() {
        let mut app = App::default();
        app.set_chats(vec![chat("a"), chat("b")]);
        app.message_rows = vec![(0, "one".to_string())];
        app.focused = Some("one".to_string());
        app.select(1);
        assert_eq!(app.focused, None);
        assert_eq!(app.message_rows, []);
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
    fn the_filter_matches_fuzzily_and_ranks_the_best_first() {
        let mut app = App::default();
        // Newest first: "rough draft" would lead without a search.
        app.set_chats(vec![
            chat("rough draft"),
            chat("beta"),
            chat("platform ops"),
        ]);
        app.filter = Some("po".into());
        let visible: Vec<&str> = app
            .visible_chats()
            .iter()
            .filter_map(|i| app.chats().get(*i).map(|c| c.id.as_str()))
            .collect();
        assert_eq!(visible.first(), Some(&"platform ops"));
        assert!(!visible.contains(&"beta"));
        assert_eq!(app.filter_highlights(&chat("platform ops")), vec![0, 9]);
    }

    #[test]
    fn pinned_chats_lead_the_list_until_unpinned() {
        let mut app = App::default();
        let mut chats = vec![chat("a"), chat("b"), chat("c")];
        for (hour, c) in (1..).zip(chats.iter_mut().rev()) {
            c.last_updated = Some(at(hour));
        }
        app.set_chats(chats);
        let order = |app: &App| -> Vec<String> {
            app.visible_chats()
                .iter()
                .filter_map(|i| app.chats().get(*i).map(|c| c.id.clone()))
                .collect()
        };
        assert_eq!(order(&app), ["a", "b", "c"]);
        app.select_last();
        assert_eq!(app.toggle_pin(), Some(true));
        assert_eq!(order(&app), ["c", "a", "b"]);
        // Moving down from a pinned chat goes into the rest of the list.
        app.select_first();
        app.select_next();
        assert_eq!(app.selected_chat_id().as_deref(), Some("a"));
        app.select_first();
        assert_eq!(app.toggle_pin(), Some(false));
        assert_eq!(order(&app), ["a", "b", "c"]);
    }

    fn ids(app: &App) -> Vec<String> {
        app.visible_chats()
            .iter()
            .filter_map(|i| app.chats().get(*i).map(|c| c.id.clone()))
            .collect()
    }

    fn three_chats() -> App {
        let mut app = App::default();
        let mut chats = vec![chat("a"), chat("b"), chat("c")];
        for (hour, c) in (1..).zip(chats.iter_mut().rev()) {
            c.last_updated = Some(at(hour));
        }
        app.set_chats(chats);
        app
    }

    #[test]
    fn the_files_go_when_another_chat_is_opened() {
        let mut app = three_chats();
        app.stage(&[PathBuf::from("/tmp/notes.txt")]);
        assert_eq!(app.attachments.len(), 1);

        app.select(1);
        assert_eq!(app.attachments.len(), 0);
    }

    #[test]
    fn the_files_stay_when_the_same_chat_is_still_the_one_that_is_open() {
        let mut app = three_chats();
        app.stage(&[PathBuf::from("/tmp/notes.txt")]);
        // The same chat again: nothing has changed, so nothing is lost.
        app.select(0);
        assert_eq!(app.attachments.len(), 1);
    }

    #[test]
    fn a_hidden_chat_leaves_the_list_but_not_the_search() {
        let mut app = three_chats();
        app.select(1);
        app.set_hidden("b", true);
        assert_eq!(ids(&app), ["a", "c"]);
        // The chat below took the hidden one's place under the cursor.
        assert_eq!(app.selected_chat_id().as_deref(), Some("c"));
        app.filter = Some("b".into());
        assert_eq!(ids(&app), ["b"]);
        app.select_first();
        app.set_hidden("b", false);
        app.clear_filter();
        assert_eq!(ids(&app), ["a", "b", "c"]);
        assert_eq!(app.selected_chat_id().as_deref(), Some("b"));
    }

    #[test]
    fn closing_a_search_on_a_hidden_chat_moves_off_it() {
        let mut app = three_chats();
        app.set_hidden("b", true);
        app.filter = Some("b".into());
        app.select_first();
        app.clear_filter();
        assert_ne!(app.selected_chat_id().as_deref(), Some("b"));
    }

    #[test]
    fn a_hidden_chat_is_never_unread() {
        let mut app = three_chats();
        app.select(0);
        let Some(last) = app.cache.chats.last_mut() else {
            return;
        };
        last.last_updated = Some(at(23));
        last.viewpoint = Some(Viewpoint {
            last_read: Some(at(1)),
            is_hidden: true,
        });
        let last = last.clone();
        assert_eq!(app.unread_count(&last), 0);
    }

    #[test]
    fn leaving_forgets_the_chat_and_its_pin() {
        let mut app = three_chats();
        app.select(1);
        app.toggle_pin();
        app.pins_changed = false;
        // "b" is pinned, so it is first; leave it.
        app.select_first();
        assert!(app.remove_chat("b"));
        assert!(app.pins_changed);
        assert_eq!(app.pinned, Vec::<String>::new());
        assert_eq!(ids(&app), ["a", "c"]);
        assert_eq!(app.selected_chat_id().as_deref(), Some("a"));
    }

    #[test]
    fn leaving_another_chat_keeps_the_selection() {
        let mut app = three_chats();
        app.select(2);
        assert!(!app.remove_chat("a"));
        assert_eq!(app.selected_chat_id().as_deref(), Some("c"));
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
            email: None,
            tenant_id: None,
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
            is_hidden: false,
        });
        let quiet = chat("quiet");
        app.set_chats(vec![quiet, busy.clone()]);
        let quiet_at = app
            .chats()
            .iter()
            .position(|c| c.id == "quiet")
            .unwrap_or(0);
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
            is_hidden: false,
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
        assert_eq!(
            app.toasts.toasts().first().map(|t| t.title.as_str()),
            Some("t6")
        );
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
        assert_eq!(app.cues, Vec::<Cue>::new());
        assert_eq!(app.fresh, HashMap::new());
        assert!(!app.animating());
    }

    #[test]
    fn a_link_is_found_by_the_row_it_is_on() {
        let app = App {
            links: vec![
                Link {
                    row: 4,
                    href: "https://example.com".into(),
                },
                Link {
                    row: 9,
                    href: "file:///tmp/picture.png".into(),
                },
            ],
            ..App::default()
        };
        assert_eq!(app.link_at(9), Some("file:///tmp/picture.png"));
        assert_eq!(app.link_at(4), Some("https://example.com"));
        assert_eq!(app.link_at(5), None);
    }
}
