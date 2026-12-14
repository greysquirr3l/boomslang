use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::api::channels::{Channel, ChannelRef, Team};
use crate::api::graph::{GraphClient, Page};
use crate::error::Result;

/// A chat (one-to-one or group) as Graph models it.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    #[serde(default)]
    pub topic: Option<String>,
    /// Graph calls this `chatType`: `oneOnOne`, `group` or `unknown`.
    #[serde(rename = "chatType", default)]
    pub conversation_type: Option<String>,
    #[serde(default)]
    pub members: Vec<ChatMember>,
    /// Graph calls this `lastMessagePreview`; present when expanded.
    #[serde(rename = "lastMessagePreview", default)]
    pub last_message: Option<ChatMessage>,
    /// When anything in the chat last changed, a new message included.
    #[serde(rename = "lastUpdatedDateTime", default)]
    pub last_updated: Option<Timestamp>,
    /// What the signed-in person has seen of the chat.
    #[serde(default)]
    pub viewpoint: Option<Viewpoint>,
    /// The tenant the chat belongs to. Graph sends it on every chat,
    /// and it is the last word when nothing else says which tenant the
    /// person hiding the chat belongs to.
    #[serde(default)]
    pub tenant_id: Option<String>,
    /// Set when this entry is a team's channel rather than a chat. Graph
    /// never sends it; boomslang fills it in, and the cache keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<ChannelRef>,
}

/// The caller's own view of a chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewpoint {
    /// The newest message Teams has recorded as read, on any device.
    #[serde(rename = "lastMessageReadDateTime", default)]
    pub last_read: Option<Timestamp>,
    /// Whether the signed-in person has hidden the chat. Teams shows it
    /// again by itself when a message is sent in it.
    #[serde(default)]
    pub is_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMember {
    /// The membership id. This is not the user's id; see `user_id`.
    #[serde(default)]
    pub id: Option<String>,
    /// The Entra user id of the member, which presence is keyed by.
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    /// The address the member writes from. Graph sends it as `email`,
    /// and it is what a mention is typed with: `@sbaker`.
    #[serde(default)]
    pub email: Option<String>,
    /// The member's home tenant, which hiding a chat has to name.
    #[serde(default)]
    pub tenant_id: Option<String>,
}

/// A message inside a chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    /// The chat the message is in, when it came from the delta query.
    ///
    /// Graph calls this `chatId`.
    #[serde(rename = "chatId", default)]
    pub chat_id: Option<String>,
    /// Graph calls this `createdDateTime`.
    #[serde(rename = "createdDateTime", default)]
    pub created_at: Option<Timestamp>,
    #[serde(default)]
    pub from: Option<IdentitySet>,
    #[serde(default)]
    pub body: Option<MessageBody>,
    /// Graph calls this `messageType`: `message`, `chatEvent`, ...
    #[serde(rename = "messageType", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
    /// Set when the message was deleted; the body is then empty.
    #[serde(rename = "deletedDateTime", default)]
    pub deleted_at: Option<Timestamp>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Set when the text was edited after sending.
    #[serde(rename = "lastEditedDateTime", default)]
    pub edited_at: Option<Timestamp>,
    /// `normal`, `high` or `urgent`.
    #[serde(default)]
    pub importance: Option<String>,
    #[serde(default)]
    pub mentions: Vec<Mention>,
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    /// What a system event message is about (call ended, member added...).
    #[serde(default)]
    pub event_detail: Option<serde_json::Value>,
    /// A channel post's subject line, when it was given one.
    #[serde(default)]
    pub subject: Option<String>,
    /// In a channel, the post this one replies to.
    #[serde(default)]
    pub reply_to_id: Option<String>,
    /// In a channel, the replies to this post, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<Self>,
}

/// A file, card or quoted reply carried by a message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Where the file itself is.
    ///
    /// Teams keeps the files in a chat in `OneDrive` or `SharePoint`, under
    /// a folder called \"Microsoft Teams Chat Files\", and this is
    /// where they live. It is a link a browser opens, because the
    /// person's own session is what signs them in.
    #[serde(default)]
    pub content_url: Option<String>,
    /// For a quoted reply, a JSON document describing the quoted message.
    #[serde(default)]
    pub content: Option<String>,
}

impl Attachment {
    /// Whether this attachment is a file, rather than a card, a tab or
    /// a quoted reply.
    pub fn is_file(&self) -> bool {
        matches!(self.content_type.as_deref(), Some("reference" | "file"))
    }
}

/// An `@mention` inside a message body.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub mention_text: Option<String>,
    #[serde(default)]
    pub mentioned: Option<IdentitySet>,
}

/// A reaction someone left on a message.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// `like`, `heart`, `laugh`, `surprised`, `sad`, `angry`, or an emoji.
    #[serde(default)]
    pub reaction_type: Option<String>,
    #[serde(default)]
    pub user: Option<IdentitySet>,
}

/// The message a reply quotes, as Teams describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotedReply {
    pub author: String,
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentitySet {
    #[serde(default)]
    pub user: Option<User>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(rename = "userPrincipalName", default)]
    pub principal_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageBody {
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
}

impl ChatMessage {
    /// The sender's display name, falling back to the raw id.
    pub fn author(&self) -> String {
        self.from
            .as_ref()
            .and_then(|i| i.user.as_ref())
            .and_then(|u| u.display_name.clone())
            .or_else(|| {
                self.from
                    .as_ref()
                    .and_then(|i| i.user.as_ref())
                    .and_then(|u| u.principal_name.clone())
            })
            .unwrap_or_else(|| "unknown".to_string())
    }

    /// The sender's user id, when the sender is a person.
    pub fn author_id(&self) -> Option<&str> {
        self.from
            .as_ref()
            .and_then(|i| i.user.as_ref())
            .and_then(|u| u.id.as_deref())
    }

    /// Whether this is a system event (member added, call ended, ...)
    /// rather than something a person wrote.
    pub fn is_event(&self) -> bool {
        self.kind.as_deref().is_some_and(|k| k != "message")
    }

    /// Whether the text changed after it was sent.
    pub const fn is_edited(&self) -> bool {
        self.edited_at.is_some() && self.deleted_at.is_none()
    }

    /// Whether the sender flagged it high-importance or urgent.
    pub fn is_important(&self) -> bool {
        matches!(self.importance.as_deref(), Some("high" | "urgent"))
    }

    /// Whether `user_id` is `@mentioned` in it.
    pub fn mentions_user(&self, user_id: &str) -> bool {
        self.mentions.iter().any(|m| {
            m.mentioned
                .as_ref()
                .and_then(|i| i.user.as_ref())
                .and_then(|u| u.id.as_deref())
                == Some(user_id)
        })
    }

    /// The pictures the message carries, as the urls they live at.
    ///
    /// Teams keeps a pasted picture as hosted content on the message
    /// and links to it from the body; the link is the only way back to
    /// it, so a message with no link has no picture to show.
    pub fn images(&self) -> Vec<String> {
        let Some(body) = self.body.as_ref().and_then(|body| body.content.as_deref()) else {
            return Vec::new();
        };
        hosted_content(body)
    }

    /// The message this one replies to, when it quotes one.
    pub fn quoted_reply(&self) -> Option<QuotedReply> {
        let attachment = self
            .attachments
            .iter()
            .find(|a| a.content_type.as_deref() == Some("messageReference"))?;
        let doc: serde_json::Value = serde_json::from_str(attachment.content.as_deref()?).ok()?;
        let preview = doc.get("messagePreview")?.as_str()?.trim().to_string();
        let author = doc
            .pointer("/messageSender/user/displayName")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("someone")
            .to_string();
        Some(QuotedReply { author, preview })
    }

    /// Reactions tallied by kind, in the order first seen, with whether
    /// `me` is among the people who left each.
    pub fn reaction_summary(&self, me: Option<&str>) -> Vec<(String, usize, bool)> {
        let mut tally: Vec<(String, usize, bool)> = Vec::new();
        for reaction in &self.reactions {
            let emoji = reaction_emoji(reaction.reaction_type.as_deref().unwrap_or("like"));
            let mine = me.is_some()
                && reaction
                    .user
                    .as_ref()
                    .and_then(|i| i.user.as_ref())
                    .and_then(|u| u.id.as_deref())
                    == me;
            match tally.iter_mut().find(|(e, _, _)| *e == emoji) {
                Some(entry) => {
                    entry.1 += 1;
                    entry.2 |= mine;
                }
                None => tally.push((emoji, 1, mine)),
            }
        }
        tally
    }

    /// A sentence describing a system event, when it is one Teams
    /// documents.
    pub fn event_text(&self) -> Option<String> {
        let detail = self.event_detail.as_ref()?;
        let kind = detail.get("@odata.type")?.as_str()?;
        let initiator = detail
            .pointer("/initiator/user/displayName")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Someone");
        let names = |key: &str| -> String {
            detail
                .get(key)
                .and_then(serde_json::Value::as_array)
                .map(|members| {
                    members
                        .iter()
                        .filter_map(|m| m.get("displayName").and_then(serde_json::Value::as_str))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "someone".to_string())
        };
        let text = match kind.trim_start_matches("#microsoft.graph.") {
            "callEndedEventMessageDetail" => {
                let duration = detail
                    .get("callDuration")
                    .and_then(serde_json::Value::as_str)
                    .map_or_else(String::new, describe_duration);
                if duration.is_empty() {
                    "📞 Call ended".to_string()
                } else {
                    format!("📞 Call ended · {duration}")
                }
            }
            "callStartedEventMessageDetail" => format!("📞 {initiator} started a call"),
            "callRecordingEventMessageDetail" => "⏺ A call was recorded".to_string(),
            "callTranscriptEventMessageDetail" => "📝 A call transcript is ready".to_string(),
            "membersAddedEventMessageDetail" => {
                format!("👋 {initiator} added {}", names("members"))
            }
            "membersDeletedEventMessageDetail" => {
                format!("🚪 {initiator} removed {}", names("members"))
            }
            "membersJoinedEventMessageDetail" => format!("👋 {} joined", names("members")),
            "membersLeftEventMessageDetail" => format!("🚪 {} left", names("members")),
            "chatRenamedEventMessageDetail" => {
                let topic = detail
                    .get("chatDisplayName")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("something new");
                format!("✏️ {initiator} renamed the chat to “{topic}”")
            }
            "messagePinnedEventMessageDetail" => format!("📌 {initiator} pinned a message"),
            "messageUnpinnedEventMessageDetail" => format!("📌 {initiator} unpinned a message"),
            "teamsAppInstalledEventMessageDetail" => format!("🧩 {initiator} added an app"),
            "teamsAppRemovedEventMessageDetail" => format!("🧩 {initiator} removed an app"),
            "meetingPolicyUpdatedEventMessageDetail" => "⚙️ Meeting settings changed".to_string(),
            _ => return None,
        };
        Some(text)
    }

    /// The message text with HTML reduced to plain lines, for display in
    /// a terminal. Attachments are listed after the text, so a message
    /// that is only a file or an image still says something.
    pub fn text(&self) -> String {
        if self.deleted_at.is_some() {
            return "(message deleted)".to_string();
        }
        let raw = self
            .body
            .as_ref()
            .and_then(|b| b.content.clone())
            .unwrap_or_default();
        let is_html = self
            .body
            .as_ref()
            .and_then(|b| b.content_type.as_deref())
            .is_some_and(|t| t.eq_ignore_ascii_case("html"));
        let mut text = if is_html { strip_html(&raw) } else { raw.trim().to_string() };

        for attachment in &self.attachments {
            // A quoted reply rides along as an attachment; the quote
            // itself is not worth repeating.
            if attachment.content_type.as_deref() == Some("messageReference") {
                continue;
            }
            let label = attachment
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "attachment".to_string());
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str("[file: ");
            text.push_str(&label);
            text.push(']');
        }
        text
    }
}

/// The emoji for a Graph reaction type. Newer clients send the emoji
/// itself, which passes through.
pub fn reaction_emoji(kind: &str) -> String {
    match kind {
        "like" => "👍",
        "heart" => "💖",
        "laugh" => "😂",
        "surprised" => "😮",
        "sad" => "😢",
        "angry" => "😡",
        other => other,
    }
    .to_string()
}

/// `PT1H2M3S`-style ISO 8601 durations, as a person would say them.
fn describe_duration(iso: &str) -> String {
    let Some(rest) = iso.strip_prefix("PT") else {
        return String::new();
    };
    let mut total = 0.0_f64;
    let mut number = String::new();
    for ch in rest.chars() {
        match ch {
            'H' | 'M' | 'S' => {
                let value: f64 = number.parse().unwrap_or(0.0);
                total += match ch {
                    'H' => value * 3600.0,
                    'M' => value * 60.0,
                    _ => value,
                };
                number.clear();
            }
            _ => number.push(ch),
        }
    }
    // Whole seconds are all a duration label needs.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let seconds = total.round().max(0.0) as u64;
    match (seconds / 3600, (seconds % 3600) / 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s:02}s"),
        (h, m, _) => format!("{h}h {m:02}m"),
    }
}

/// HTML-to-text for Teams message bodies.
///
/// Block-level tags become line breaks, images become a placeholder,
/// every other tag is dropped, and the entities Teams emits are decoded.
fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch != '<' {
            out.push(ch);
            continue;
        }
        let mut tag = String::new();
        for c in chars.by_ref() {
            if c == '>' {
                break;
            }
            tag.push(c);
        }
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match name.as_str() {
            "br" => out.push('\n'),
            "p" | "div" | "li" | "tr" | "blockquote" | "h1" | "h2" | "h3" if closing => {
                out.push('\n');
            }
            "li" => out.push_str("• "),
            "img" => out.push_str("[image]"),
            _ => {}
        }
    }

    let decoded = decode_entities(&out);
    // Trim each line and squeeze runs of blank lines down to one.
    let mut lines: Vec<&str> = Vec::new();
    for line in decoded.lines().map(str::trim_end) {
        if line.trim().is_empty() && lines.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Decode the named entities Teams uses, plus numeric ones.
fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let decoded = tail.find(';').filter(|end| *end <= 10).and_then(|end| {
            let entity = &tail[1..end];
            let ch = match entity {
                "nbsp" => Some(' '),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ => entity.strip_prefix('#').and_then(|num| {
                    let code = num
                        .strip_prefix(['x', 'X'])
                        .map_or_else(|| num.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok());
                    code.and_then(char::from_u32)
                }),
            };
            ch.map(|c| (c, end))
        });
        if let Some((ch, end)) = decoded {
            out.push(ch);
            rest = tail.get(end + 1..).unwrap_or_default();
        } else {
            out.push('&');
            rest = tail.get(1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    out
}

impl Chat {
    /// A label for the chat list: the topic, or the other participants.
    pub fn label(&self) -> String {
        self.label_for(None)
    }

    /// When the chat last saw a message, for ordering and unread state.
    pub fn last_activity(&self) -> Option<Timestamp> {
        self.last_message
            .as_ref()
            .and_then(|m| m.created_at)
            .or(self.last_updated)
    }

    /// Whether there is something newer than `seen_locally` and than what
    /// Teams recorded as read. A message of your own is never unread.
    pub fn is_unread(&self, seen_locally: Option<Timestamp>, me: Option<&str>) -> bool {
        let Some(activity) = self.last_activity() else {
            return false;
        };
        if me.is_some()
            && self.last_message.as_ref().and_then(ChatMessage::author_id) == me
        {
            return false;
        }
        let read = self.viewpoint.as_ref().and_then(|v| v.last_read);
        let seen = match (read, seen_locally) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        // With no read marker at all there is nothing to compare against;
        // calling everything unread would be noise.
        seen.is_some_and(|seen| activity > seen)
    }

    /// The entry for a team's channel, which the chat list shows beside
    /// the chats.
    pub fn from_channel(team: &Team, channel: &Channel) -> Self {
        Self {
            id: channel.id.clone(),
            topic: Some(channel.display_name.clone().unwrap_or_else(|| "channel".to_string())),
            conversation_type: Some("channel".into()),
            channel: Some(ChannelRef {
                team_id: team.id.clone(),
                team_name: team.display_name.clone().unwrap_or_else(|| "team".to_string()),
                channel_id: channel.id.clone(),
                membership_type: channel.membership_type.clone(),
            }),
            ..Self::default()
        }
    }

    /// Whether this entry is a team's channel.
    pub const fn is_channel(&self) -> bool {
        self.channel.is_some()
    }

    /// Whether the signed-in person has hidden the chat.
    pub fn is_hidden(&self) -> bool {
        self.viewpoint.as_ref().is_some_and(|v| v.is_hidden)
    }

    /// The membership of a user in this chat.
    pub fn member(&self, user_id: &str) -> Option<&ChatMember> {
        self.members.iter().find(|m| m.user_id.as_deref() == Some(user_id))
    }

    /// The tenant of the person `user_id` in this chat.
    ///
    /// Graph's `teamworkUserIdentity` needs the home tenant of the
    /// person the chat is hidden for, and refuses the request without
    /// one. The member list knows it exactly; a meeting chat does not
    /// always list its people, so the caller has to look elsewhere.
    pub fn member_tenant(&self, user_id: &str) -> Option<&str> {
        self.member(user_id).and_then(|m| m.tenant_id.as_deref())
    }

    /// Whether a person can leave the chat. A one-on-one chat has no way
    /// out; it can only be hidden.
    pub fn can_leave(&self) -> bool {
        !self.is_channel() && self.conversation_type.as_deref() != Some("oneOnOne")
    }

    /// The other person in a one-on-one chat.
    pub fn counterpart(&self, me: Option<&str>) -> Option<&ChatMember> {
        if self.conversation_type.as_deref() != Some("oneOnOne") {
            return None;
        }
        self.members
            .iter()
            .find(|m| me.is_none() || m.user_id.as_deref() != me)
    }

    /// A label that leaves the signed-in person out of the member list,
    /// so a one-on-one chat is named after the other person.
    pub fn label_for(&self, me: Option<&str>) -> String {
        if let Some(topic) = self.topic.as_ref().filter(|t| !t.is_empty()) {
            return topic.clone();
        }
        let others: Vec<&ChatMember> = self
            .members
            .iter()
            .filter(|m| me.is_none() || m.user_id.as_deref() != me)
            .collect();
        // A chat with only yourself in it is still worth a name.
        let members = if others.is_empty() {
            self.members.iter().collect()
        } else {
            others
        };
        let names: Vec<String> = members
            .iter()
            .filter_map(|m| m.display_name.clone())
            .collect();
        if names.is_empty() {
            format!("chat {}", self.id.chars().take(8).collect::<String>())
        } else {
            names.join(", ")
        }
    }
}

/// A round of changed messages, and the cursor to the next round.
///
/// The delta query answers with the messages that changed in every chat
/// the person is in, and with a link that remembers where it got to.
#[derive(Debug, Clone, Default)]
pub struct DeltaRound {
    /// The messages that changed.
    pub messages: Vec<ChatMessage>,
    /// The link to the next round, when the round is done.
    pub cursor: Option<String>,
}

/// One page of a chat's messages, newest first, and the link to the
/// page of older messages when there is one.
#[derive(Debug, Clone, Default)]
pub struct MessagePage {
    pub messages: Vec<ChatMessage>,
    pub older: Option<String>,
}

/// The signed-in person, from `GET /me`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
}

/// A person a new chat is started with.
#[derive(Debug, Clone, Serialize)]
pub struct NewChatMember {
    #[serde(rename = "@odata.type")]
    pub kind: &'static str,
    pub roles: Vec<&'static str>,
    #[serde(rename = "user@odata.bind")]
    pub bind: String,
}

impl NewChatMember {
    /// A member who owns the chat.
    fn owner(user_id: &str) -> Self {
        Self {
            kind: "#microsoft.graph.aadUserConversationMember",
            roles: vec!["owner"],
            bind: format!("https://graph.microsoft.com/v1.0/users('{user_id}')"),
        }
    }
}

/// The chat to make.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateChatBody {
    /// Graph calls this `chatType`: `oneOnOne` or `group`.
    pub chat_type: &'static str,
    /// Everyone who will be in the chat, the person asking included.
    pub members: Vec<NewChatMember>,
}

/// The body of a message to send.
///
/// Graph reads a body without a content type as plain text, and the
/// property is `contentType` — in camel case, the way Graph spells
/// everything. A body that carries a mention has to be HTML, because
/// that is the only way the `<at>` element reaches Teams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingBody {
    /// `text` or `html`; absent for plain text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// The message itself.
    pub content: String,
}

/// An `@mention` on its way out.
///
/// The number is what the `<at>` element in the body refers to, and it
/// has to agree with the order the mentions are listed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingMention {
    /// The number the body's `<at>` element carries.
    pub id: i64,
    /// The name shown where the mention is.
    pub mention_text: String,
    /// The person mentioned.
    pub mentioned: MentionedIdentity,
}

/// Who a mention names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionedIdentity {
    /// The person.
    pub user: MentionedUser,
}

/// The person a mention names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionedUser {
    /// The Entra user id, which is how Graph names a person.
    pub id: String,
    /// The name shown in the chat.
    pub display_name: String,
}

/// A message ready to send: the body Graph wants, and the people it
/// mentions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingMessage {
    /// The body.
    pub body: OutgoingBody,
    /// The mentions, if any.
    pub mentions: Vec<OutgoingMention>,
}

/// The body of a message that carries mentions.
#[derive(Serialize)]
struct OutgoingSendBody<'a> {
    body: &'a OutgoingBody,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mentions: Vec<OutgoingMention>,
}

/// A user as hiding a chat names them: Graph's `teamworkUserIdentity`.
///
/// The tenant is not optional. Graph refuses a hiding request that does
/// not name one — "`TenantId` for the user must be specified" — so the
/// type carries it rather than letting it be left out by accident.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserIdentity {
    pub id: String,
    pub tenant_id: String,
}

#[derive(Serialize)]
struct HideBody<'a> {
    user: &'a UserIdentity,
}

/// The body of a request that marks a chat read for the person.
#[derive(Serialize)]
struct MarkReadBody<'a> {
    user: &'a UserIdentity,
}

/// The body of a request that sets or takes back a reaction.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReactionBody {
    /// Graph wants the reaction as the character itself: `👍`.
    reaction_type: String,
}

/// One page of a delta round: the messages, the link to the rest of
/// the round, and the link to the round after it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeltaPage {
    #[serde(default)]
    value: Vec<ChatMessage>,
    #[serde(rename = "@odata.nextLink", default)]
    next_link: Option<String>,
    #[serde(rename = "@odata.deltaLink", default)]
    delta_link: Option<String>,
}

/// The body of a reply that quotes other messages.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QuoteReplyBody<'a> {
    /// The messages being quoted.
    message_ids: &'a [String],
    /// The reply itself.
    reply_message: QuoteReplyMessage<'a>,
}

/// The message a quote reply carries.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QuoteReplyMessage<'a> {
    body: &'a OutgoingBody,
}

/// Chat operations. Each one maps onto a documented Graph endpoint.
pub struct Chats<'a> {
    graph: &'a GraphClient,
    page_size: usize,
}

impl<'a> Chats<'a> {
    pub const fn new(graph: &'a GraphClient, page_size: usize) -> Self {
        Self {
            graph,
            page_size: if page_size == 0 { 1 } else { page_size },
        }
    }

    /// `GET /me/chats` — the signed-in user's chats, with their members
    /// expanded so a chat without a topic can be named after its people,
    /// and, when `with_preview`, the last message of each.
    pub async fn list(&self, with_preview: bool) -> Result<Vec<Chat>> {
        let expand = if with_preview {
            "members,lastMessagePreview"
        } else {
            "members"
        };
        // Graph caps `$top` at 50 when `$expand` is present.
        let mut path = format!("/me/chats?$expand={expand}&$top={}", self.page_size.min(50));
        let mut chats: Vec<Chat> = Vec::new();
        // One page is enough for a terminal; follow one more if the first
        // is full so the list does not look artificially short.
        for _ in 0..2 {
            let page: Page<Chat> = self.graph.get(&path).await?;
            chats.extend(page.value);
            match page.next_link {
                Some(next) if chats.len() < self.page_size * 2 => path = next,
                _ => break,
            }
        }
        Ok(chats)
    }

    /// `GET /chats/{chat-id}/messages` — the newest page, newest first.
    pub async fn messages(&self, chat_id: &str) -> Result<MessagePage> {
        let path = format!(
            "/chats/{chat_id}/messages?$top={}&$orderby=createdDateTime desc",
            self.page_size.min(50)
        );
        self.page(&path).await
    }

    /// Follow a `nextLink` to the next-older page of messages.
    pub async fn page(&self, link: &str) -> Result<MessagePage> {
        let page: Page<ChatMessage> = self.graph.get(link).await?;
        Ok(MessagePage {
            messages: page.value,
            older: page.next_link,
        })
    }

    /// `POST /chats/{chat-id}/hideForUser` or `unhideForUser` — hide the
    /// chat from the signed-in person's list, or show it again. Delegated
    /// callers can only do this for themselves. Needs `Chat.ReadWrite`.
    pub async fn set_hidden(&self, chat_id: &str, user: &UserIdentity, hidden: bool) -> Result<()> {
        let verb = if hidden { "hideForUser" } else { "unhideForUser" };
        let body = HideBody { user };
        self.graph
            .post_no_content(&format!("/chats/{chat_id}/{verb}"), &body)
            .await
    }

    /// `POST /chats/{chat-id}/markChatReadForUser` — tell Graph that
    /// the chat has been read, so the other devices show it read too.
    ///
    /// This is a beta endpoint. Microsoft says the beta APIs are subject
    /// to change and are not supported in production use, so this is
    /// opt-in. It needs `Chat.ReadWrite`, which the sign-in already
    /// asks for, and it answers with no content.
    pub async fn mark_read(&self, chat_id: &str, user: &UserIdentity) -> Result<()> {
        let body = MarkReadBody { user };
        self.graph
            .post_no_content(&format!("/chats/{chat_id}/markChatReadForUser"), &body)
            .await
    }

    /// `POST /chats/{chat-id}/messages/{message-id}/setReaction` — react
    /// to a message.
    ///
    /// Graph wants the reaction as the character itself: `👍`. Needs
    /// `Chat.ReadWrite` and `ChatMessage.Send`, which the sign-in
    /// already asks for.
    pub async fn set_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        reaction: &str,
    ) -> Result<()> {
        let body = ReactionBody {
            reaction_type: reaction.to_string(),
        };
        self.graph
            .post_no_content(
                &format!("/chats/{chat_id}/messages/{message_id}/setReaction"),
                &body,
            )
            .await
    }

    /// `POST /chats/{chat-id}/messages/{message-id}/unsetReaction` — take
    /// a reaction back.
    pub async fn unset_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        reaction: &str,
    ) -> Result<()> {
        let body = ReactionBody {
            reaction_type: reaction.to_string(),
        };
        self.graph
            .post_no_content(
                &format!("/chats/{chat_id}/messages/{message_id}/unsetReaction"),
                &body,
            )
            .await
    }

    /// `POST /users/{user-id}/chats/{chat-id}/messages/{message-id}/softDelete`
    /// — delete a message.
    ///
    /// The person is in the path, because Graph wants to know whose
    /// message it is. Needs `Chat.ReadWrite`. The message is not gone
    /// for good: Graph keeps it for a while, and `undo_delete` brings
    /// it back.
    pub async fn delete_message(
        &self,
        user_id: &str,
        chat_id: &str,
        message_id: &str,
    ) -> Result<()> {
        self.graph
            .post_nothing(&format!(
                "/users/{user_id}/chats/{chat_id}/messages/{message_id}/softDelete"
            ))
            .await
    }

    /// `POST /users/{user-id}/chats/{chat-id}/messages/{message-id}/undoSoftDelete`
    /// — bring a deleted message back.
    pub async fn undo_delete(&self, user_id: &str, chat_id: &str, message_id: &str) -> Result<()> {
        self.graph
            .post_nothing(&format!(
                "/users/{user_id}/chats/{chat_id}/messages/{message_id}/undoSoftDelete"
            ))
            .await
    }

    /// `GET /users/{user-id}/chats/getAllMessages/delta` — the messages
    /// that changed in every chat the person is in.
    ///
    /// The cursor is the link the last round ended with. Without one
    /// this is the first round, and it asks only for what changed from
    /// now on: the older messages are fetched a chat at a time, which
    /// is what the cache is built from.
    ///
    /// A round can run to several pages; all of them are read, so the
    /// cursor that comes back is the one for the next round.
    ///
    /// This is an application-only query: it needs an app token with
    /// `Chat.Read.All`, not the person's own token.
    pub async fn delta(&self, user_id: &str, cursor: Option<&str>) -> Result<DeltaRound> {
        let mut path = cursor.map_or_else(
            || {
                let since = format!("{:.3}", Timestamp::now());
                format!(
                    "/users/{user_id}/chats/getAllMessages/delta?$filter=lastModifiedDateTime gt {since}"
                )
            },
            ToString::to_string,
        );
        let mut messages = Vec::new();
        let mut next_cursor = None;
        loop {
            let page: DeltaPage = self.graph.get(&path).await?;
            messages.extend(page.value);
            // The cursor arrives with the last page of the round; a
            // round that is not finished has a link to the rest of it
            // instead.
            next_cursor = page.delta_link.or(next_cursor);
            match page.next_link {
                Some(next) => path = next,
                None => break,
            }
        }
        Ok(DeltaRound {
            messages,
            cursor: next_cursor,
        })
    }

    /// `POST /chats/{chat-id}/messages/replyWithQuote` — reply, quoting
    /// the messages named.
    ///
    /// The quoted messages are named by id, and the reply itself is an
    /// ordinary message body. Graph puts the quote into the reply when
    /// it comes back.
    pub async fn reply_with_quote(
        &self,
        chat_id: &str,
        message_ids: &[String],
        body: &OutgoingBody,
    ) -> Result<ChatMessage> {
        let body = QuoteReplyBody {
            message_ids,
            reply_message: QuoteReplyMessage { body },
        };
        self.graph
            .post(&format!("/chats/{chat_id}/messages/replyWithQuote"), &body)
            .await
    }

    /// `DELETE /chats/{chat-id}/members/{membership-id}` — with the
    /// signed-in person's own membership, leave the chat. Needs
    /// `ChatMember.ReadWrite`, which takes an administrator's consent.
    pub async fn remove_member(&self, chat_id: &str, membership_id: &str) -> Result<()> {
        self.graph
            .delete(&format!("/chats/{chat_id}/members/{membership_id}"))
            .await
    }

    /// `POST /chats` — start a chat with one person.
    ///
    /// A one-to-one chat is idempotent: when a chat with that person
    /// already exists, Graph hands that one back rather than making a
    /// second one. Needs `Chat.Create`.
    pub async fn create_one_on_one(&self, my_id: &str, their_id: &str) -> Result<Chat> {
        let body = CreateChatBody {
            chat_type: "oneOnOne",
            members: vec![
                NewChatMember::owner(my_id),
                NewChatMember::owner(their_id),
            ],
        };
        self.graph.post("/chats", &body).await
    }

    /// `POST /chats` — start a chat with several people.
    ///
    /// Graph takes the person asking and the people they name, and
    /// makes a group chat of them. Needs `Chat.Create`.
    pub async fn create_group(&self, my_id: &str, their_ids: &[String]) -> Result<Chat> {
        let mut members = vec![NewChatMember::owner(my_id)];
        members.extend(their_ids.iter().map(|id| NewChatMember::owner(id)));
        let body = CreateChatBody {
            chat_type: "group",
            members,
        };
        self.graph.post("/chats", &body).await
    }

    /// `POST /chats/{chat-id}/messages` — send a message.
    ///
    /// A message with no mention goes out as plain text, the way it
    /// always has. One with mentions goes out as HTML, because that is
    /// the only way Teams renders them.
    pub async fn send(&self, chat_id: &str, message: &OutgoingMessage) -> Result<ChatMessage> {
        let body = OutgoingSendBody {
            body: &message.body,
            mentions: message.mentions.clone(),
        };
        self.graph.post(&format!("/chats/{chat_id}/messages"), &body).await
    }
}

/// The hosted content a body links to: the pictures pasted into it.
///
/// Teams puts the picture itself on the message and leaves a link to
/// it in the body, so the link is all there is to fetch.
fn hosted_content(body: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut rest = body;
    while let Some(at) = rest.find("<img") {
        let tag = &rest[at..];
        rest = &rest[at + 4..];
        let Some(end) = tag.find('>') else {
            break;
        };
        let Some(src) = attribute(&tag[..end], "src") else {
            continue;
        };
        if src.contains("/hostedContents/") && !urls.contains(&src) {
            urls.push(src);
        }
    }
    urls
}

/// The value of an attribute in a tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = tag[from..].find(name) {
        let at = from + at;
        from = at + name.len();
        let spaced = tag[..at].chars().next_back().is_some_and(char::is_whitespace);
        let after = tag[at + name.len()..].trim_start();
        if !spaced || !after.starts_with('=') {
            continue;
        }
        let value = after[1..].trim_start();
        let quote = value.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let value = &value[1..];
        let end = value.find(quote)?;
        return Some(value[..end].replace("&amp;", "&"));
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    use crate::auth::lock_unpoisoned;
    use crate::testkit::OrDie;

    fn message(content: &str, content_type: &str) -> ChatMessage {
        ChatMessage {
            id: "m1".into(),
            created_at: None,
            from: Some(IdentitySet {
                user: Some(User {
                    id: Some("u1".into()),
                    display_name: Some("Ada".into()),
                    principal_name: None,
                }),
            }),
            body: Some(MessageBody {
                content: Some(content.into()),
                content_type: Some(content_type.into()),
            }),
            kind: None,
            web_url: None,
            ..ChatMessage::default()
        }
    }

    #[test]
    fn the_send_body_carries_the_content_and_nothing_else(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let message = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: "hello".to_string(),
            },
            mentions: Vec::new(),
        };
        let body = OutgoingSendBody {
            body: &message.body,
            mentions: message.mentions.clone(),
        };

        let json = serde_json::to_value(&body)?;
        let inner = json
            .get("body")
            .and_then(serde_json::Value::as_object)
            .ok_or("the body was not an object")?;

        assert_eq!(
            inner.get("content").and_then(serde_json::Value::as_str),
            Some("hello")
        );
        assert!(!inner.contains_key("content_type"));
        assert!(!inner.contains_key("contentType"));
        // No mention, so no mention list goes with it.
        assert!(json.get("mentions").is_none());
        Ok(())
    }

    #[test]
    fn a_body_with_a_mention_is_html_and_carries_the_mention(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let message = OutgoingMessage {
            body: OutgoingBody {
                content_type: Some("html".to_string()),
                content: "<div><at id=\"0\">Ada</at> hello</div>".to_string(),
            },
            mentions: vec![OutgoingMention {
                id: 0,
                mention_text: "Ada".to_string(),
                mentioned: MentionedIdentity {
                    user: MentionedUser {
                        id: "u1".to_string(),
                        display_name: "Ada".to_string(),
                    },
                },
            }],
        };
        let body = OutgoingSendBody {
            body: &message.body,
            mentions: message.mentions.clone(),
        };

        let json = serde_json::to_value(&body)?;
        let inner = json
            .get("body")
            .and_then(serde_json::Value::as_object)
            .ok_or("the body was not an object")?;
        assert_eq!(
            inner.get("contentType").and_then(serde_json::Value::as_str),
            Some("html")
        );
        let mentions = json
            .get("mentions")
            .and_then(serde_json::Value::as_array)
            .ok_or("the mentions were not a list")?;
        assert_eq!(mentions.len(), 1);
        assert_eq!(
            mentions
                .first()
                .and_then(|m| m.get("id"))
                .and_then(serde_json::Value::as_i64),
            Some(0)
        );
        assert_eq!(
            mentions
                .first()
                .and_then(|m| m.get("mentioned"))
                .and_then(|m| m.get("user"))
                .and_then(|u| u.get("id"))
                .and_then(serde_json::Value::as_str),
            Some("u1")
        );
        Ok(())
    }

    #[test]
    fn a_message_carries_the_time_it_was_sent(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let raw = r#"{
            "id": "1",
            "createdDateTime": "2026-12-10T21:03:27.417Z",
            "body": { "contentType": "html", "content": "<p>hi</p>" }
        }"#;

        let message: ChatMessage = serde_json::from_str(raw)?;
        assert_eq!(
            message.created_at.map(|at| at.to_string()),
            Some("2026-12-10T21:03:27.417Z".to_string())
        );
        assert_eq!(message.text(), "hi");
        Ok(())
    }

    #[test]
    fn html_bodies_are_reduced_to_text() {
        let m = message("<p>hello <b>world</b></p>", "html");
        assert_eq!(m.text(), "hello world");
    }

    #[test]
    fn paragraphs_and_breaks_become_lines() {
        let m = message("<p>one</p><p>two<br>three</p><p>&nbsp;</p>", "html");
        assert_eq!(m.text(), "one\ntwo\nthree");
    }

    #[test]
    fn numeric_entities_are_decoded() {
        let m = message("it&#39;s &#x2014; fine &amp; good &unknown;", "html");
        assert_eq!(m.text(), "it's \u{2014} fine & good &unknown;");
    }

    #[test]
    fn a_new_chat_names_both_people(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let body = CreateChatBody {
            chat_type: "oneOnOne",
            members: vec![
                NewChatMember::owner("me"),
                NewChatMember::owner("them"),
            ],
        };
        let json = serde_json::to_value(&body)?;
        assert_eq!(
            json.get("chatType").and_then(serde_json::Value::as_str),
            Some("oneOnOne")
        );
        let members = json
            .get("members")
            .and_then(serde_json::Value::as_array)
            .ok_or("the members were not a list")?;
        assert_eq!(members.len(), 2);
        let first = members.first().ok_or("the first member was missing")?;
        let second = members.get(1).ok_or("the second member was missing")?;
        assert_eq!(
            first
                .get("user@odata.bind")
                .and_then(serde_json::Value::as_str),
            Some("https://graph.microsoft.com/v1.0/users('me')")
        );
        assert_eq!(
            second
                .get("user@odata.bind")
                .and_then(serde_json::Value::as_str),
            Some("https://graph.microsoft.com/v1.0/users('them')")
        );
        assert_eq!(
            first
                .get("roles")
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(1)
        );
        Ok(())
    }

    #[test]
    fn an_image_only_message_still_says_something() {
        let m = message("<p><img src=\"x\"></p>", "html");
        assert_eq!(m.text(), "[image]");
    }

    #[test]
    fn a_message_knows_the_pictures_it_carries() {
        let url = "https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc";
        let m = message(
            &format!("<p>look</p><p><img src=\"{url}\"></p>"),
            "html",
        );
        assert_eq!(m.images(), vec![url.to_string()]);
    }

    #[test]
    fn only_the_pictures_teams_hosts_are_looked_for() {
        let m = message(
            "<p><img src=\"https://example.com/cat.png\"></p><p><img src=\"https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc\"></p>",
            "html",
        );
        assert_eq!(
            m.images(),
            vec![
                "https://graph.microsoft.com/v1.0/chats/c/messages/m/hostedContents/abc".to_string()
            ]
        );
    }

    #[test]
    fn a_file_says_where_it_lives() {
        let json = r#"{
            "id": "a-1",
            "contentType": "reference",
            "name": "plan.pdf",
            "contentUrl": "https://contoso.sharepoint.com/personal/x/Documents/plan.pdf"
        }"#;
        let attachment: Attachment = serde_json::from_str(json).or_die("the attachment parses");
        assert!(attachment.is_file());
        assert_eq!(
            attachment.content_url.as_deref(),
            Some("https://contoso.sharepoint.com/personal/x/Documents/plan.pdf")
        );
    }

    #[test]
    fn a_card_is_not_a_file() {
        let attachment = Attachment {
            content_type: Some("application/vnd.microsoft.card.adaptive".into()),
            ..Attachment::default()
        };
        assert!(!attachment.is_file());
        assert!(attachment.content_url.is_none());
    }

    #[test]
    fn a_file_is_listed_after_the_text() {
        let mut m = message("<p>see this</p>", "html");
        m.attachments.push(Attachment {
            content_type: Some("reference".into()),
            name: Some("plan.pdf".into()),
            ..Attachment::default()
        });
        m.attachments.push(Attachment {
            content_type: Some("messageReference".into()),
            ..Attachment::default()
        });
        assert_eq!(m.text(), "see this\n[file: plan.pdf]");
    }

    #[test]
    fn a_one_on_one_chat_is_named_after_the_other_person() {
        let member = |id: &str, name: &str| ChatMember {
            id: Some(format!("membership-{id}")),
            user_id: Some(id.into()),
            display_name: Some(name.into()),
            email: None,
            tenant_id: None,
        };
        let chat = Chat {
            id: "c1".into(),
            topic: None,
            conversation_type: Some("oneOnOne".into()),
            members: vec![member("me", "Me Myself"), member("u2", "Grace")],
            ..Chat::default()
        };
        assert_eq!(chat.label_for(Some("me")), "Grace");
    }

    #[test]
    fn plain_text_bodies_are_left_alone() {
        let m = message("hello world", "text");
        assert_eq!(m.text(), "hello world");
    }

    #[test]
    fn the_author_falls_back_to_unknown() {
        let mut m = message("hi", "text");
        m.from = None;
        assert_eq!(m.author(), "unknown");
    }

    #[test]
    fn a_group_chat_without_a_topic_lists_its_members() {
        let chat = Chat {
            id: "c1".into(),
            topic: None,
            conversation_type: Some("group".into()),
            members: vec![ChatMember {
                id: Some("u1".into()),
                user_id: Some("u1".into()),
                display_name: Some("Ada".into()),
                email: None,
                tenant_id: None,
            }],
            ..Chat::default()
        };
        assert_eq!(chat.label(), "Ada");
    }

    #[test]
    fn the_hide_body_names_the_user_and_tenant(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let user = UserIdentity { id: "u1".into(), tenant_id: "t1".into() };
        let json = serde_json::to_value(HideBody { user: &user })?;
        assert_eq!(json, serde_json::json!({"user": {"id": "u1", "tenantId": "t1"}}));
        Ok(())
    }

    #[test]
    fn a_meeting_chat_names_its_own_tenant(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        // A meeting chat does not always list its people, so the member
        // list cannot be the only source of the tenant.
        let chat: Chat =
            serde_json::from_str(r#"{"id":"c1","chatType":"meeting","tenantId":"t1"}"#)?;
        assert_eq!(chat.member_tenant("me"), None);
        assert_eq!(chat.tenant_id.as_deref(), Some("t1"));
        Ok(())
    }

    #[test]
    fn the_members_own_tenant_is_the_one_named(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let chat: Chat = serde_json::from_str(
            r#"{"id":"c1","tenantId":"t2","members":[{"userId":"me","tenantId":"t1"}]}"#,
        )?;
        assert_eq!(chat.member_tenant("me"), Some("t1"));
        Ok(())
    }

    #[test]
    fn a_chat_with_no_tenant_anywhere_names_none(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let chat: Chat = serde_json::from_str(r#"{"id":"c1"}"#)?;
        assert_eq!(chat.member_tenant("me"), None);
        assert_eq!(chat.tenant_id, None);
        Ok(())
    }

    #[test]
    fn a_hidden_chat_is_read_from_its_viewpoint(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let chat: Chat = serde_json::from_str(
            r#"{"id":"c1","viewpoint":{"isHidden":true,"lastMessageReadDateTime":null}}"#,
        )?;
        assert!(chat.is_hidden());
        let shown: Chat = serde_json::from_str(r#"{"id":"c2","viewpoint":{}}"#)?;
        assert!(!shown.is_hidden());
        Ok(())
    }

    #[test]
    fn a_topic_wins_over_the_member_list() {
        let chat = Chat {
            id: "c1".into(),
            topic: Some("Design".into()),
            conversation_type: Some("group".into()),
            members: vec![ChatMember {
                id: Some("u1".into()),
                user_id: Some("u1".into()),
                display_name: Some("Ada".into()),
                email: None,
                tenant_id: None,
            }],
            ..Chat::default()
        };
        assert_eq!(chat.label(), "Design");
    }

    #[test]
    fn a_chat_without_members_falls_back_to_its_id() {
        let chat = Chat {
            id: "0123456789abcdef".into(),
            topic: None,
            conversation_type: None,
            members: Vec::new(),
            ..Chat::default()
        };
        assert_eq!(chat.label(), "chat 01234567");
    }

    /// A bearer that always answers, for the test server to be asked by.
    struct Always;

    impl crate::auth::BearerSource for Always {
        fn bearer(&self) -> crate::auth::CredentialFuture<'_> {
            Box::pin(async move {
                Ok(crate::auth::AccessToken::new(
                    crate::auth::Redacted::new("token".to_string()),
                    crate::auth::Audience::parse("https://graph.microsoft.com")?,
                    Timestamp::now(),
                ))
            })
        }
    }

    /// Runs a future to its end, on a runtime of its own.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .or_die("a runtime")
            .block_on(future)
    }

    /// A server on the loopback that records what it was asked, and
    /// answers with the given body.
    fn recording(body: &str) -> (String, Arc<Mutex<Vec<String>>>) {
        let answer = body.to_string();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").or_die("a port to bind");
        let port = listener.local_addr().or_die("an address").port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut chunk = [0_u8; 1024];
                // The request is whole when the body has arrived.
                while !whole(&request) {
                    let read = std::io::Read::read(&mut stream, &mut chunk).unwrap_or(0);
                    let Some(piece) = chunk.get(..read) else {
                        break;
                    };
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(piece);
                }
                let request = String::from_utf8_lossy(&request).to_string();
                lock_unpoisoned(&sink).push(request);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                    answer.len()
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                let _ = std::io::Write::flush(&mut stream);
            }
        });
        (format!("http://127.0.0.1:{port}"), asked)
    }

    /// A server on the loopback that answers a delta round: the first
    /// request gets a link to the rest of the round, the second the
    /// cursor for the round after it.
    fn delta_server() -> (String, Arc<Mutex<Vec<String>>>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").or_die("a port to bind");
        let port = listener.local_addr().or_die("an address").port();
        let base = format!("http://127.0.0.1:{port}");
        let host = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut chunk = [0_u8; 1024];
                while !whole(&request) {
                    let read = std::io::Read::read(&mut stream, &mut chunk).unwrap_or(0);
                    let Some(piece) = chunk.get(..read) else {
                        break;
                    };
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(piece);
                }
                let request = String::from_utf8_lossy(&request).to_string();
                let seen = lock_unpoisoned(&sink).len();
                lock_unpoisoned(&sink).push(request);
                let body = if seen == 0 {
                    // The first page of the round: there is more of it.
                    format!(
                        r#"{{"@odata.nextLink":"{host}/next","value":[{{"id":"m1","chatId":"c1"}}]}}"#
                    )
                } else {
                    // The last page: the cursor for the round after it.
                    format!(
                        r#"{{"@odata.deltaLink":"{host}/cursor","value":[{{"id":"m2","chatId":"c2"}}]}}"#
                    )
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                let _ = std::io::Write::flush(&mut stream);
            }
        });
        (base, asked)
    }

    #[test]
    fn a_delta_round_is_read_to_the_end_and_keeps_the_cursor() {
        let (base, asked) = delta_server();
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        let round = block_on(chats.delta("me", None)).or_die("the round is read");

        // Both pages of the round are read.
        assert_eq!(round.messages.len(), 2);
        let first = round.messages.first().or_die("the first message");
        assert_eq!(first.id, "m1");
        assert_eq!(first.chat_id.as_deref(), Some("c1"));
        // The cursor is the link to the next round.
        assert!(
            round.cursor.as_deref().is_some_and(|c| c.ends_with("/cursor")),
            "{:?}",
            round.cursor
        );

        let requests = {
            let asked = lock_unpoisoned(&asked);
            asked.clone()
        };
        assert_eq!(requests.len(), 2);
        // The first round asks only for what changed from now on.
        let first_request = requests.first().or_die("the first request");
        assert!(
            first_request.starts_with("GET /users/me/chats/getAllMessages/delta?"),
            "{first_request}"
        );
        assert!(
            first_request.contains("lastModifiedDateTime"),
            "{first_request}"
        );
        // The rest of the round is asked for by the link it gave.
        let second_request = requests.get(1).or_die("the second request");
        assert!(second_request.starts_with("GET /next "), "{second_request}");
    }

    #[test]
    fn a_delta_round_with_a_cursor_asks_for_the_cursor() {
        let (base, asked) = delta_server();
        let cursor = format!("{base}/cursor");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        block_on(chats.delta("me", Some(&cursor))).or_die("the round is read");

        let request = {
            let asked = lock_unpoisoned(&asked);
            asked.first().cloned().or_die("a request")
        };
        assert!(request.starts_with("GET /cursor "), "{request}");
    }

    /// Whether the request read so far is the whole one: the headers,
    /// and the body they promised.
    fn whole(request: &[u8]) -> bool {
        let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
            return false;
        };
        let Some(headers) = request.get(..at).map(String::from_utf8_lossy) else {
            return false;
        };
        let length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.trim().eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        request.len() >= at + 4 + length
    }

    /// The request the server was asked, the first one.
    fn first_request(asked: &Arc<Mutex<Vec<String>>>) -> String {
        let asked = lock_unpoisoned(asked);
        asked.first().cloned().or_die("a request")
    }

    #[test]
    fn a_read_receipt_is_a_post_to_the_chat() {
        let (base, asked) = recording("");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        let user = UserIdentity {
            id: "me".into(),
            tenant_id: "t1".into(),
        };
        block_on(chats.mark_read("c1", &user)).or_die("the receipt is sent");

        let request = first_request(&asked);
        assert!(
            request.starts_with("POST /chats/c1/markChatReadForUser "),
            "{request}"
        );
        assert!(
            request.contains(r#"{"user":{"id":"me","tenantId":"t1"}}"#),
            "{request}"
        );
    }

    #[test]
    fn a_reaction_is_a_post_to_the_message() {
        let (base, asked) = recording("");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        block_on(chats.set_reaction("c1", "m1", "👍")).or_die("the reaction is sent");

        let request = first_request(&asked);
        assert!(
            request.starts_with("POST /chats/c1/messages/m1/setReaction "),
            "{request}"
        );
        assert!(request.contains(r#"{"reactionType":"👍"}"#), "{request}");
    }

    #[test]
    fn a_reaction_can_be_taken_back() {
        let (base, asked) = recording("");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        block_on(chats.unset_reaction("c1", "m1", "👍")).or_die("the reaction is taken back");

        let request = first_request(&asked);
        assert!(
            request.starts_with("POST /chats/c1/messages/m1/unsetReaction "),
            "{request}"
        );
    }

    #[test]
    fn a_deletion_names_the_person_the_message_is() {
        let (base, asked) = recording("");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        block_on(chats.delete_message("me", "c1", "m1")).or_die("the message is deleted");

        let request = first_request(&asked);
        assert!(
            request.starts_with("POST /users/me/chats/c1/messages/m1/softDelete "),
            "{request}"
        );
    }

    #[test]
    fn a_deleted_message_can_be_brought_back() {
        let (base, asked) = recording("");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        block_on(chats.undo_delete("me", "c1", "m1")).or_die("the message comes back");

        let request = first_request(&asked);
        assert!(
            request.starts_with("POST /users/me/chats/c1/messages/m1/undoSoftDelete "),
            "{request}"
        );
    }

    #[test]
    fn a_quote_reply_names_the_messages_it_quotes() {
        let (base, asked) = recording(r#"{"id":"m2"}"#);
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        let body = OutgoingBody {
            content_type: Some("text".to_string()),
            content: "on it".to_string(),
        };
        block_on(chats.reply_with_quote("c1", &["m1".to_string()], &body)).or_die("the reply is sent");

        let request = first_request(&asked);
        assert!(
            request.starts_with("POST /chats/c1/messages/replyWithQuote "),
            "{request}"
        );
        assert!(request.contains(r#""messageIds":["m1"]"#), "{request}");
        assert!(
            request.contains(r#""replyMessage":{"body":{"contentType":"text","content":"on it"}}"#),
            "{request}"
        );
    }

    #[test]
    fn a_group_chat_names_everyone_in_it() {
        let (base, asked) = recording(r#"{"id":"c2"}"#);
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let chats = Chats::new(&graph, 50);
        let chat = block_on(chats.create_group(
            "me",
            &["u1".to_string(), "u2".to_string()],
        ))
        .or_die("the chat is made");
        assert_eq!(chat.id, "c2");

        let request = first_request(&asked);
        assert!(request.starts_with("POST /chats "), "{request}");
        assert!(request.contains(r#""chatType":"group""#), "{request}");
        assert!(request.contains("users('u1')"), "{request}");
        assert!(request.contains("users('u2')"), "{request}");
    }
}
