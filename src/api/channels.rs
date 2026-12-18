//! Teams and their channels.
//!
//! A channel is a run of threads: root posts, each with its replies. Graph
//! returns the posts sorted by the latest activity anywhere in a thread,
//! not by when they were posted, and leaves the replies out unless asked
//! for them with `$expand=replies`.
//!
//! What each call needs:
//!
//! | Call | Permission | Admin consent |
//! | --- | --- | --- |
//! | teams you belong to | `Team.ReadBasic.All` | no |
//! | a team's channels | `Channel.ReadBasic.All` | no |
//! | a channel's posts and replies | `ChannelMessage.Read.All` | yes |
//! | post or reply | `ChannelMessage.Send` | no |

use serde::{Deserialize, Serialize};

use crate::api::chats::{ChatMessage, MessagePage, OutgoingBody, OutgoingMention, OutgoingMessage};
use crate::api::graph::{GraphClient, Page};
use crate::error::Result;

/// A team the signed-in person belongs to. `joinedTeams` fills in only
/// these fields.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_archived: Option<bool>,
}

/// A channel in a team.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// `standard`, `private` or `shared`.
    #[serde(default)]
    pub membership_type: Option<String>,
    #[serde(default)]
    pub is_archived: Option<bool>,
}

/// Where a channel is: enough to address it, and to name it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRef {
    pub team_id: String,
    pub team_name: String,
    pub channel_id: String,
    /// `standard`, `private` or `shared`.
    #[serde(default)]
    pub membership_type: Option<String>,
}

/// The body of a channel post, with the people it mentions.
#[derive(Serialize)]
struct OutgoingPostBody<'a> {
    body: &'a OutgoingBody,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mentions: Vec<OutgoingMention>,
}

/// Channel operations. Each one maps onto a documented Graph endpoint.
pub struct Channels<'a> {
    graph: &'a GraphClient,
    page_size: usize,
}

impl<'a> Channels<'a> {
    pub const fn new(graph: &'a GraphClient, page_size: usize) -> Self {
        Self {
            graph,
            page_size: if page_size == 0 { 1 } else { page_size },
        }
    }

    /// `GET /me/joinedTeams` — the teams the signed-in person is a direct
    /// member of.
    pub async fn joined_teams(&self) -> Result<Vec<Team>> {
        let page: Page<Team> = self.graph.get("/me/joinedTeams").await?;
        Ok(page.value)
    }

    /// `GET /teams/{team-id}/channels` — the channels of a team that the
    /// signed-in person can see. Private and shared channels they are not
    /// in are left out.
    pub async fn list(&self, team_id: &str) -> Result<Vec<Channel>> {
        let page: Page<Channel> = self
            .graph
            .get(&format!("/teams/{team_id}/channels"))
            .await?;
        Ok(page.value)
    }

    /// `GET /teams/{team-id}/channels/{channel-id}/messages` — a page of
    /// threads with their replies, newest post first.
    ///
    /// Graph orders the page by each thread's latest activity; it is put
    /// in posting order here, so the page reads like a chat's.
    pub async fn threads(&self, channel: &ChannelRef) -> Result<MessagePage> {
        let path = format!(
            "/teams/{}/channels/{}/messages?$top={}&$expand=replies",
            channel.team_id,
            channel.channel_id,
            self.page_size.min(50)
        );
        self.page(&path).await
    }

    /// Follow a `nextLink` to the next page of threads.
    pub async fn page(&self, link: &str) -> Result<MessagePage> {
        let page: Page<ChatMessage> = self.graph.get(link).await?;
        let mut messages = page.value;
        for message in &mut messages {
            message.replies.sort_by_key(|r| r.created_at);
        }
        messages.sort_by_key(|m| std::cmp::Reverse(m.created_at));
        Ok(MessagePage {
            messages,
            older: page.next_link,
        })
    }

    /// `POST .../messages` — start a thread, or with `reply_to`,
    /// `POST .../messages/{message-id}/replies` — reply in one.
    /// `POST /teams/{team-id}/channels/{channel-id}/messages` — post a
    /// message, or a reply to one.
    ///
    /// A message with no mention goes out as plain text. One with
    /// mentions goes out as HTML, because that is the only way Teams
    /// renders them.
    pub async fn post(
        &self,
        channel: &ChannelRef,
        reply_to: Option<&str>,
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        let base = format!(
            "/teams/{}/channels/{}/messages",
            channel.team_id, channel.channel_id
        );
        let path = match reply_to {
            Some(root) => format!("{base}/{root}/replies"),
            None => base,
        };
        let body = OutgoingPostBody {
            body: &message.body,
            mentions: message.mentions.clone(),
        };
        self.graph.post(&path, &body).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::chats::{MentionedIdentity, MentionedUser};

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_channel_reads_from_graph() -> TestResult {
        let channel: Channel = serde_json::from_str(
            r#"{"id":"19:abc@thread.tacv2","displayName":"General","membershipType":"standard","isArchived":false}"#,
        )?;
        assert_eq!(channel.display_name.as_deref(), Some("General"));
        assert_eq!(channel.membership_type.as_deref(), Some("standard"));
        Ok(())
    }

    #[test]
    fn a_thread_carries_its_replies() -> TestResult {
        let root: ChatMessage = serde_json::from_str(
            r#"{"id":"1","subject":"Release","replies":[{"id":"2","replyToId":"1"}]}"#,
        )?;
        assert_eq!(root.subject.as_deref(), Some("Release"));
        assert_eq!(
            root.replies.first().and_then(|r| r.reply_to_id.as_deref()),
            Some("1")
        );
        Ok(())
    }

    #[test]
    fn a_post_body_carries_only_the_content() -> TestResult {
        let body = OutgoingPostBody {
            body: &OutgoingBody {
                content_type: None,
                content: "hi".into(),
            },
            mentions: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(body)?,
            serde_json::json!({"body": {"content": "hi"}})
        );
        Ok(())
    }

    #[test]
    fn a_post_with_a_mention_carries_the_mention() -> TestResult {
        let body = OutgoingPostBody {
            body: &OutgoingBody {
                content_type: Some("html".into()),
                content: "<div><at id=\"0\">Ada</at> hi</div>".into(),
            },
            mentions: vec![OutgoingMention {
                id: 0,
                mention_text: "Ada".into(),
                mentioned: MentionedIdentity {
                    user: MentionedUser {
                        id: "u1".into(),
                        display_name: "Ada".into(),
                    },
                },
            }],
        };
        let json = serde_json::to_value(body)?;
        assert_eq!(
            json.get("body").and_then(|b| b.get("contentType")),
            Some(&serde_json::json!("html"))
        );
        assert!(json.get("mentions").is_some());
        Ok(())
    }
}
