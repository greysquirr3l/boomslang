//! A local copy of the chats and messages already loaded.
//!
//! The UI reads from here, never straight from Graph: switching to a chat
//! shows what was last seen at once, and a fetch in the background brings
//! it up to date. The cache is also written to disk, so a fresh start
//! opens with the chat list and recent history instead of a blank screen.
//!
//! Messages are kept oldest first and deduplicated by id, so overlapping
//! pages, a resent poll and a message echoed back after sending all merge
//! into one history without special cases.

use std::collections::HashMap;

use jiff::Timestamp;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::api::chats::{Chat, ChatMessage, IdentitySet, MessagePage, Reaction, User};
use crate::config::restrict_permissions;
use crate::error::Result;

/// The on-disk format this build reads and writes. A file in any other
/// format is ignored and rebuilt.
const FORMAT: u32 = 1;

/// How many messages per chat are written to disk. Older ones are kept
/// for the session, and fetched again on demand next time.
pub const DISK_MESSAGES_PER_CHAT: usize = 200;

/// Whether there is more history above what is held.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Older {
    /// Not known yet: the newest page has to be fetched to learn it.
    #[default]
    Unknown,
    /// More history, at this Graph `nextLink`.
    More(String),
    /// This is the start of the chat.
    Done,
}

impl Older {
    fn from_link(link: Option<String>) -> Self {
        link.map_or(Self::Done, Self::More)
    }
}

/// One chat's messages, oldest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct History {
    pub messages: Vec<ChatMessage>,
    pub older: Older,
}

impl History {
    /// Insert or replace each message by id. Returns whether anything
    /// changed.
    fn upsert(&mut self, incoming: Vec<ChatMessage>) -> bool {
        let mut changed = false;
        let mut appended = false;
        for message in incoming {
            match self.messages.iter_mut().find(|m| m.id == message.id) {
                Some(existing) if *existing != message => {
                    *existing = message;
                    changed = true;
                }
                Some(_) => {}
                None => {
                    self.messages.push(message);
                    changed = true;
                    appended = true;
                }
            }
        }
        if appended {
            // Stable, so messages without a timestamp keep their place.
            self.messages.sort_by_key(|m| m.created_at);
        }
        changed
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageCache {
    #[serde(default)]
    format: u32,
    /// Whose chats these are. A cache for someone else is discarded.
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub chats: Vec<Chat>,
    #[serde(default)]
    histories: HashMap<String, History>,
    /// When each chat was last looked at here, for unread state.
    #[serde(default)]
    seen: HashMap<String, Timestamp>,
    /// Where the delta query got to, so the next round carries on.
    #[serde(default)]
    delta_cursor: Option<String>,
    /// The theme the person chose, so the next run starts in it.
    #[serde(default)]
    theme: Option<String>,
    /// Whether anything changed since the last save.
    #[serde(skip)]
    dirty: bool,
}

impl Default for MessageCache {
    fn default() -> Self {
        Self {
            format: FORMAT,
            user_id: None,
            chats: Vec::new(),
            histories: HashMap::new(),
            seen: HashMap::new(),
            delta_cursor: None,
            theme: None,
            dirty: false,
        }
    }
}

impl MessageCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read the cache file. A missing, unreadable or outdated file gives
    /// an empty cache: the cache is only ever a head start.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .filter(|cache| cache.format == FORMAT)
            .unwrap_or_default()
    }

    pub fn history(&self, chat_id: &str) -> Option<&History> {
        self.histories.get(chat_id)
    }

    /// Find a message in a chat, or in one of its threads.
    ///
    /// A channel keeps its replies inside the post they answer, so a
    /// reply is found by looking inside the posts as well.
    fn message_mut(&mut self, chat_id: &str, message_id: &str) -> Option<&mut ChatMessage> {
        let history = self.histories.get_mut(chat_id)?;
        let index = history
            .messages
            .iter()
            .position(|message| message.id == message_id);
        if let Some(index) = index {
            return history.messages.get_mut(index);
        }
        history
            .messages
            .iter_mut()
            .find_map(|post| post.replies.iter_mut().find(|reply| reply.id == message_id))
    }

    /// Leave a reaction on a message, or take it back.
    ///
    /// The reaction is the character Graph wants, and it is left by
    /// the signed-in person, so the chip on the message says whose it
    /// is.
    pub fn set_reaction(
        &mut self,
        chat_id: &str,
        message_id: &str,
        reaction: &str,
        me: &str,
        leave: bool,
    ) -> bool {
        let Some(message) = self.message_mut(chat_id, message_id) else {
            return false;
        };
        let mine = message.has_reaction(me, reaction);
        match (leave, mine) {
            (true, false) => {
                message.reactions.push(Reaction {
                    reaction_type: Some(reaction.to_string()),
                    user: Some(IdentitySet {
                        user: Some(User {
                            id: Some(me.to_string()),
                            display_name: None,
                            principal_name: None,
                        }),
                    }),
                });
            }
            (false, true) => {
                message.reactions.retain(|held| !held.is_mine(me, reaction));
            }
            _ => return false,
        }
        self.dirty = true;
        true
    }

    /// Mark a message as deleted, the way Graph does: the body goes,
    /// and what is left says the message is gone.
    pub fn delete_message(&mut self, chat_id: &str, message_id: &str) -> bool {
        let Some(message) = self.message_mut(chat_id, message_id) else {
            return false;
        };
        if message.deleted_at.is_some() {
            return false;
        }
        message.deleted_at = Some(Timestamp::now());
        message.body = None;
        self.dirty = true;
        true
    }

    /// Record who is signed in. A cache that belongs to somebody else is
    /// emptied, so one account never sees another's chats.
    pub fn set_user(&mut self, user_id: &str) {
        if self.user_id.as_deref() == Some(user_id) {
            return;
        }
        if self.user_id.is_some() {
            self.chats.clear();
            self.histories.clear();
            self.seen.clear();
        }
        self.user_id = Some(user_id.to_string());
        self.dirty = true;
    }

    /// When a chat was last looked at here.
    pub fn seen(&self, chat_id: &str) -> Option<Timestamp> {
        self.seen.get(chat_id).copied()
    }

    /// Record that a chat was looked at, up to `at`. Never moves backward.
    pub fn mark_seen(&mut self, chat_id: &str, at: Timestamp) {
        let entry = self.seen.entry(chat_id.to_string()).or_insert(at);
        if at > *entry {
            *entry = at;
        }
        self.dirty = true;
    }

    /// The chat with this id, to change.
    pub fn chat_mut(&mut self, chat_id: &str) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|c| c.id == chat_id)
    }

    /// Where the delta query got to, so the next round carries on from
    /// there.
    pub fn delta_cursor(&self) -> Option<&str> {
        self.delta_cursor.as_deref()
    }

    /// Remember where the delta query got to.
    pub fn set_delta_cursor(&mut self, cursor: Option<String>) {
        if self.delta_cursor != cursor {
            self.delta_cursor = cursor;
            self.dirty = true;
        }
    }

    /// The theme the person chose last time, if they chose one.
    pub fn theme(&self) -> Option<&str> {
        self.theme.as_deref()
    }

    /// Remember the theme the person chose, so the next run starts in
    /// it.
    pub fn set_theme(&mut self, name: &str) {
        if self.theme.as_deref() != Some(name) {
            self.theme = Some(name.to_string());
            self.dirty = true;
        }
    }

    /// Merge the messages that changed, into the chats they belong to.
    ///
    /// The delta query answers with the messages of every chat at once,
    /// and each one says which chat it is in. Returns whether anything
    /// changed.
    pub fn merge_changed(&mut self, messages: Vec<ChatMessage>) -> bool {
        let mut by_chat: HashMap<String, Vec<ChatMessage>> = HashMap::new();
        for message in messages {
            let Some(chat_id) = message.chat_id.clone() else {
                continue;
            };
            by_chat.entry(chat_id).or_default().push(message);
        }
        let mut changed = false;
        for (chat_id, messages) in by_chat {
            let history = self.histories.entry(chat_id).or_default();
            changed |= history.upsert(messages);
        }
        self.dirty |= changed;
        changed
    }

    pub fn set_chats(&mut self, chats: Vec<Chat>) {
        let changed = chats.len() != self.chats.len()
            || chats.iter().zip(&self.chats).any(|(a, b)| {
                a.id != b.id
                    || a.topic != b.topic
                    || a.members != b.members
                    || a.tenant_id != b.tenant_id
                    || a.last_activity() != b.last_activity()
                    || a.is_hidden() != b.is_hidden()
            });
        self.chats = chats;
        self.dirty |= changed;
    }

    /// Add a chat that was just made, at the top of the list.
    pub fn add_chat(&mut self, chat: Chat) {
        self.chats.insert(0, chat);
        self.dirty = true;
    }

    /// Mark a chat hidden or shown. Returns whether the chat was held.
    pub fn set_hidden(&mut self, chat_id: &str, hidden: bool) -> bool {
        let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) else {
            return false;
        };
        chat.viewpoint
            .get_or_insert(crate::api::chats::Viewpoint {
                last_read: None,
                is_hidden: false,
            })
            .is_hidden = hidden;
        self.dirty = true;
        true
    }

    /// Forget a chat and its history, as after leaving it.
    pub fn remove_chat(&mut self, chat_id: &str) {
        self.chats.retain(|c| c.id != chat_id);
        self.histories.remove(chat_id);
        self.seen.remove(chat_id);
        self.dirty = true;
    }

    /// Merge the newest page of a chat. Returns whether anything changed.
    pub fn merge_latest(&mut self, chat_id: &str, page: MessagePage) -> bool {
        let history = self.histories.entry(chat_id.to_string()).or_default();
        let mut incoming = page.messages;
        incoming.reverse();

        let overlaps = incoming
            .iter()
            .any(|m| history.messages.iter().any(|held| held.id == m.id));
        let changed = if history.messages.is_empty() || !overlaps {
            // Either nothing is held yet, or more happened while away than
            // one page covers. Either way the held history no longer joins
            // up with the new page, so start again from it.
            let changed = history.messages != incoming;
            history.messages = incoming;
            history.older = Older::from_link(page.older);
            changed
        } else {
            let changed = history.upsert(incoming);
            if history.older == Older::Unknown {
                // Pages overlap and merge by id, so a link to page two is
                // safe even when more than one page is already held.
                history.older = Older::from_link(page.older);
            }
            changed
        };
        self.dirty |= changed;
        changed
    }

    /// Merge a page of older messages. Returns whether anything changed.
    pub fn merge_older(&mut self, chat_id: &str, page: MessagePage) -> bool {
        let history = self.histories.entry(chat_id.to_string()).or_default();
        let changed = history.upsert(page.messages);
        // Graph hands out a next link even when the next page is empty, so
        // a page that adds nothing is the start of the chat.
        history.older = if changed {
            Older::from_link(page.older)
        } else {
            Older::Done
        };
        self.dirty = true;
        changed
    }

    /// Forget where older history lives, after the link stopped working.
    pub fn forget_older(&mut self, chat_id: &str) {
        if let Some(history) = self.histories.get_mut(chat_id) {
            history.older = Older::Unknown;
        }
    }

    /// Add a message this client just sent.
    pub fn push_sent(&mut self, chat_id: &str, message: ChatMessage) {
        let history = self.histories.entry(chat_id.to_string()).or_default();
        self.dirty |= history.upsert(vec![message]);
    }

    /// Put a reply that was just sent into its thread. Returns whether the
    /// thread was held; when it was not, the next fetch brings both.
    pub fn push_reply(&mut self, channel_id: &str, root_id: &str, reply: ChatMessage) -> bool {
        let Some(root) = self
            .histories
            .get_mut(channel_id)
            .and_then(|h| h.messages.iter_mut().find(|m| m.id == root_id))
        else {
            return false;
        };
        if let Some(held) = root.replies.iter_mut().find(|r| r.id == reply.id) {
            *held = reply;
        } else {
            root.replies.push(reply);
            root.replies.sort_by_key(|r| r.created_at);
        }
        self.dirty = true;
        true
    }

    pub fn clear(&mut self) {
        *self = Self::new();
        self.dirty = true;
    }

    /// Whether there are changes to save, clearing the flag.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// Serialise for disk, keeping only the newest messages of each chat.
    pub fn to_json(&self) -> Result<String> {
        #[derive(Serialize)]
        struct OnDisk<'a> {
            format: u32,
            user_id: &'a Option<String>,
            chats: &'a [Chat],
            histories: HashMap<&'a String, History>,
            seen: &'a HashMap<String, Timestamp>,
            delta_cursor: &'a Option<String>,
            theme: &'a Option<String>,
        }

        let histories: HashMap<&String, History> = self
            .histories
            .iter()
            .map(|(id, history)| {
                let skip = history
                    .messages
                    .len()
                    .saturating_sub(DISK_MESSAGES_PER_CHAT);
                let older = if skip > 0 {
                    // The link pointed past the oldest message held, which
                    // is no longer the oldest one written.
                    Older::Unknown
                } else {
                    history.older.clone()
                };
                let messages = history.messages.get(skip..).unwrap_or_default().to_vec();
                (id, History { messages, older })
            })
            .collect();

        Ok(serde_json::to_string(&OnDisk {
            format: FORMAT,
            user_id: &self.user_id,
            chats: &self.chats,
            histories,
            seen: &self.seen,
            delta_cursor: &self.delta_cursor,
            theme: &self.theme,
        })?)
    }
}

/// Write the cache file owner-only, replacing the old one atomically so
/// a crash mid-write never leaves a truncated file behind.
pub fn save(path: &Path, json: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, json)?;
    restrict_permissions(&temp)?;
    std::fs::rename(&temp, path)?;
    Ok(())
}

/// Remove the cache file, if there is one.
pub fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use jiff::{civil, tz::TimeZone};

    use super::*;

    use crate::testkit::OrDie;

    fn message(id: &str, minute: u32) -> ChatMessage {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "createdDateTime": civil::date(2026, 12, 10)
                .at(12, i8::try_from(minute).unwrap_or(0), 0, 0)
                .to_zoned_datetime(TimeZone::UTC)
                .map(|z| z.timestamp())
                .ok(),
            "body": { "contentType": "text", "content": id },
        }))
        .unwrap_or_else(|_| ChatMessage {
            id: id.into(),
            ..ChatMessage::default()
        })
    }

    /// A page as Graph returns it: newest first.
    fn page(ids: &[(&str, u32)], older: Option<&str>) -> MessagePage {
        MessagePage {
            messages: ids.iter().rev().map(|(id, m)| message(id, *m)).collect(),
            older: older.map(str::to_string),
        }
    }

    fn ids(cache: &MessageCache, chat: &str) -> Vec<String> {
        cache.history(chat).map_or_else(Vec::new, |h| {
            h.messages.iter().map(|m| m.id.clone()).collect()
        })
    }

    #[test]
    fn a_sent_reply_joins_its_thread() {
        let mut cache = MessageCache::new();
        cache.merge_latest(
            "chan",
            MessagePage {
                messages: vec![message("root", 1)],
                older: None,
            },
        );
        let mut reply = message("r1", 2);
        reply.reply_to_id = Some("root".into());
        assert!(cache.push_reply("chan", "root", reply.clone()));
        assert!(cache.push_reply("chan", "root", reply));
        let replies = cache
            .history("chan")
            .and_then(|h| h.messages.first())
            .map_or(0, |root| root.replies.len());
        assert_eq!(replies, 1);
        assert!(!cache.push_reply("chan", "missing", message("r2", 3)));
    }

    #[test]
    fn the_first_page_is_held_oldest_first() {
        let mut cache = MessageCache::new();
        assert!(cache.merge_latest("c", page(&[("a", 1), ("b", 2)], Some("next"))));
        assert_eq!(ids(&cache, "c"), ["a", "b"]);
        assert_eq!(
            cache.history("c").map(|h| h.older.clone()),
            Some(Older::More("next".into()))
        );
    }

    #[test]
    fn a_repeated_poll_changes_nothing() {
        let mut cache = MessageCache::new();
        cache.merge_latest("c", page(&[("a", 1), ("b", 2)], None));
        cache.take_dirty();
        assert!(!cache.merge_latest("c", page(&[("a", 1), ("b", 2)], None)));
        assert!(!cache.take_dirty());
    }

    #[test]
    fn new_messages_join_the_end_and_older_pages_the_start() {
        let mut cache = MessageCache::new();
        cache.merge_latest("c", page(&[("b", 2), ("c", 3)], Some("p2")));
        cache.merge_older("c", page(&[("a", 1)], None));
        cache.merge_latest("c", page(&[("c", 3), ("d", 4)], Some("p2-again")));
        assert_eq!(ids(&cache, "c"), ["a", "b", "c", "d"]);
        // The start was reached; a later poll does not reopen it.
        assert_eq!(
            cache.history("c").map(|h| h.older.clone()),
            Some(Older::Done)
        );
    }

    #[test]
    fn an_empty_older_page_is_the_start_whatever_its_link_says() {
        let mut cache = MessageCache::new();
        cache.merge_latest("c", page(&[("a", 1)], Some("p2")));
        cache.merge_older("c", page(&[], Some("p3")));
        assert_eq!(
            cache.history("c").map(|h| h.older.clone()),
            Some(Older::Done)
        );
    }

    #[test]
    fn a_page_that_does_not_join_up_replaces_the_history() {
        let mut cache = MessageCache::new();
        cache.merge_latest("c", page(&[("a", 1), ("b", 2)], None));
        cache.merge_latest("c", page(&[("x", 30), ("y", 31)], Some("p2")));
        assert_eq!(ids(&cache, "c"), ["x", "y"]);
        assert_eq!(
            cache.history("c").map(|h| h.older.clone()),
            Some(Older::More("p2".into()))
        );
    }

    #[test]
    fn a_sent_message_is_not_doubled_by_the_next_poll() {
        let mut cache = MessageCache::new();
        cache.merge_latest("c", page(&[("a", 1)], None));
        cache.push_sent("c", message("b", 2));
        cache.merge_latest("c", page(&[("a", 1), ("b", 2)], None));
        assert_eq!(ids(&cache, "c"), ["a", "b"]);
    }

    #[test]
    fn the_delta_cursor_survives_a_reload() {
        let mut cache = MessageCache::new();
        cache.set_delta_cursor(Some(
            "http://example.test/delta?$deltatoken=abc".to_string(),
        ));
        let json = cache.to_json().or_die("the cache is written");
        let back: MessageCache = serde_json::from_str(&json).or_die("the cache is read");
        assert_eq!(
            back.delta_cursor(),
            Some("http://example.test/delta?$deltatoken=abc")
        );
    }

    #[test]
    fn changed_messages_join_the_chat_they_belong_to() {
        let mut cache = MessageCache::new();
        let messages = vec![
            ChatMessage {
                id: "m1".into(),
                chat_id: Some("c1".into()),
                ..ChatMessage::default()
            },
            ChatMessage {
                id: "m2".into(),
                chat_id: Some("c2".into()),
                ..ChatMessage::default()
            },
            // A message with no chat has nowhere to go.
            ChatMessage {
                id: "m3".into(),
                ..ChatMessage::default()
            },
        ];
        assert!(cache.merge_changed(messages));
        assert_eq!(cache.history("c1").map(|h| h.messages.len()), Some(1));
        assert_eq!(cache.history("c2").map(|h| h.messages.len()), Some(1));
        // Nothing is held for a chat that was never named.
        assert!(cache.history("c3").is_none());
    }

    #[test]
    fn seen_never_moves_backward_and_survives_a_reload()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut cache = MessageCache::new();
        let later = civil::date(2026, 12, 10)
            .at(13, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map(|z| z.timestamp())
            .ok()
            .ok_or("time")?;
        let earlier = civil::date(2026, 12, 10)
            .at(12, 0, 0, 0)
            .to_zoned_datetime(TimeZone::UTC)
            .map(|z| z.timestamp())
            .ok()
            .ok_or("time")?;
        cache.mark_seen("c", later);
        cache.mark_seen("c", earlier);
        assert_eq!(cache.seen("c"), Some(later));

        let reloaded: MessageCache = serde_json::from_str(&cache.to_json()?)?;
        assert_eq!(reloaded.seen("c"), Some(later));
        Ok(())
    }

    #[test]
    fn another_accounts_cache_is_discarded() {
        let mut cache = MessageCache::new();
        cache.set_user("me");
        cache.merge_latest("c", page(&[("a", 1)], None));
        cache.set_user("me");
        assert_eq!(ids(&cache, "c"), ["a"]);
        cache.set_user("someone-else");
        assert_eq!(ids(&cache, "c"), Vec::<String>::new());
    }

    #[test]
    fn the_theme_survives_the_round_trip_to_disk()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut cache = MessageCache::new();
        cache.set_theme("synthwave");

        let dir = std::env::temp_dir().join(format!("boomslang-theme-{}", std::process::id()));
        let path = dir.join("messages.json");
        save(&path, &cache.to_json()?)?;

        let loaded = MessageCache::load(&path);
        assert_eq!(loaded.theme(), Some("synthwave"));

        remove(&path)?;
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }

    #[test]
    fn the_disk_copy_is_trimmed_and_reloads() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let mut cache = MessageCache::new();
        let many: Vec<(String, u32)> = (0..DISK_MESSAGES_PER_CHAT + 5)
            .map(|i| (format!("m{i:04}"), 0))
            .collect();
        let refs: Vec<(&str, u32)> = many.iter().map(|(id, m)| (id.as_str(), *m)).collect();
        cache.merge_latest("c", page(&refs, Some("p2")));

        let dir = std::env::temp_dir().join(format!("boomslang-cache-{}", std::process::id()));
        let path = dir.join("messages.json");
        save(&path, &cache.to_json()?)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path)?.permissions().mode() & 0o777,
                0o600
            );
        }

        let loaded = MessageCache::load(&path);
        let held = loaded.history("c").ok_or("no history")?;
        assert_eq!(held.messages.len(), DISK_MESSAGES_PER_CHAT);
        assert_eq!(held.messages.last().map(|m| m.id.as_str()), Some("m0204"));
        assert_eq!(held.older, Older::Unknown);

        remove(&path)?;
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }
}
