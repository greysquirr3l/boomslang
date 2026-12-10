use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::graph::{GraphClient, Page};
use crate::error::Result;

/// A chat (one-to-one or group) as Graph models it.
#[derive(Debug, Clone, Deserialize, Serialize)]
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
    #[serde(default)]
    pub last_message: Option<ChatMessage>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMember {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(rename = "userPrincipalName", default)]
    pub principal_name: Option<String>,
}

/// A message inside a chat.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    /// Graph calls this `createdDateTime`.
    #[serde(rename = "createdDateTime", default)]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub from: Option<IdentitySet>,
    #[serde(default)]
    pub body: Option<MessageBody>,
    /// Graph calls this `messageType`: `message`, `chatEvent`, ...
    #[serde(rename = "messageType", default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentitySet {
    #[serde(default)]
    pub user: Option<User>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(rename = "userPrincipalName", default)]
    pub principal_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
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

    /// The message text with HTML stripped, for display in a terminal.
    pub fn text(&self) -> String {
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
        if is_html {
            strip_html(&raw)
        } else {
            raw
        }
    }
}

/// Minimal HTML-to-text: drop tags, decode the handful of entities that
/// show up in Teams message bodies.
fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

impl Chat {
    /// A label for the chat list: the topic, or the other participants.
    pub fn label(&self) -> String {
        if let Some(topic) = self.topic.as_ref().filter(|t| !t.is_empty()) {
            return topic.clone();
        }
        let names: Vec<String> = self
            .members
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

/// The body of a chat message send.
///
/// The write side of a chat message takes a content string and nothing
/// else. Graph's `chatMessageBody` has no `content_type` property — it
/// belongs to the channel message body — and the endpoint refuses the
/// whole request when it is present.
#[derive(Serialize)]
struct SendBody {
    body: SendInner,
}

#[derive(Serialize)]
struct SendInner {
    content: String,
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

    /// `GET /me/chats` — the signed-in user's chats.
    pub async fn list(&self) -> Result<Vec<Chat>> {
        let mut path = format!("/me/chats?$top={}", self.page_size);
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

    /// `GET /chats/{chat-id}/messages` — newest first.
    pub async fn messages(&self, chat_id: &str) -> Result<Vec<ChatMessage>> {
        let path = format!(
            "/chats/{chat_id}/messages?$top={}&$orderby=createdDateTime desc",
            self.page_size
        );
        let page: Page<ChatMessage> = self.graph.get(&path).await?;
        Ok(page.value)
    }

    /// `POST /chats/{chat-id}/messages` — send a plain-text message.
    pub async fn send(&self, chat_id: &str, content: &str) -> Result<ChatMessage> {
        let body = SendBody {
            body: SendInner {
                content: content.to_string(),
            },
        };
        self.graph.post(&format!("/chats/{chat_id}/messages"), &body).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        }
    }

    #[test]
    fn the_send_body_carries_the_content_and_nothing_else(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let body = SendBody {
            body: SendInner {
                content: "hello".to_string(),
            },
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
            message.created_at.map(|at| at.to_rfc3339()),
            Some("2026-12-10T21:03:27.417+00:00".to_string())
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
                display_name: Some("Ada".into()),
                principal_name: None,
            }],
            last_message: None,
        };
        assert_eq!(chat.label(), "Ada");
    }

    #[test]
    fn a_topic_wins_over_the_member_list() {
        let chat = Chat {
            id: "c1".into(),
            topic: Some("Design".into()),
            conversation_type: Some("group".into()),
            members: vec![ChatMember {
                id: Some("u1".into()),
                display_name: Some("Ada".into()),
                principal_name: None,
            }],
            last_message: None,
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
            last_message: None,
        };
        assert_eq!(chat.label(), "chat 01234567");
    }
}
