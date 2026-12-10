use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::api::graph::GraphClient;
use crate::error::Result;

/// A cloud communications call.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    pub id: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub direction: Option<String>,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub participants: Option<serde_json::Value>,
    /// The media session Graph hands back. boomslang does not carry media
    /// itself — see the calls section of the README.
    #[serde(default)]
    pub media_config: Option<serde_json::Value>,
}

impl Call {
    /// The call state Graph reports ("incoming", "established", ...).
    pub fn state(&self) -> &str {
        self.state.as_deref().unwrap_or("unknown")
    }
}

/// Graph cloud communications.
///
/// Creating a call through `/communications/calls` is an **application**
/// permission API — the delegated form is documented as "Not supported".
/// These calls therefore need an app-only token (client credentials) and
/// application permissions such as `Calls.Initiate.All`, not the user
/// token the chat and presence paths use.
pub struct Calls<'a> {
    graph: &'a GraphClient,
}

impl<'a> Calls<'a> {
    pub const fn new(graph: &'a GraphClient) -> Self {
        Self { graph }
    }

    /// `POST /communications/calls` — place an outgoing call to a user.
    pub async fn create_to_user(&self, user_id: &str, modalities: &[&str]) -> Result<Call> {
        #[derive(Serialize)]
        struct Identity {
            #[serde(rename = "@odata.type")]
            odatatype: &'static str,
            user: UserRef,
        }
        #[derive(Serialize)]
        struct UserRef {
            id: String,
        }
        #[derive(Serialize)]
        struct Participant {
            #[serde(rename = "@odata.type")]
            odatatype: &'static str,
            identity: Identity,
        }
        #[derive(Serialize)]
        struct Participants {
            #[serde(rename = "@odata.type")]
            odatatype: &'static str,
            participants: Vec<Participant>,
        }
        #[derive(Serialize)]
        struct Body {
            #[serde(rename = "@odata.type")]
            odatatype: &'static str,
            state: &'static str,
            requested_modalities: Vec<String>,
            participants: Participants,
        }

        let body = Body {
            odatatype: "#microsoft.graph.call",
            state: "outgoing",
            requested_modalities: modalities.iter().map(ToString::to_string).collect(),
            participants: Participants {
                odatatype: "#microsoft.graph.invitationParticipantInfo",
                participants: vec![Participant {
                    odatatype: "#microsoft.graph.invitationParticipantInfo",
                    identity: Identity {
                        odatatype: "#microsoft.graph.identity",
                        user: UserRef {
                            id: user_id.to_string(),
                        },
                    },
                }],
            },
        };
        self.graph.post("/communications/calls", &body).await
    }

    /// `GET /communications/calls/{call-id}`
    pub async fn get(&self, call_id: &str) -> Result<Call> {
        self.graph
            .get(&format!("/communications/calls/{call_id}"))
            .await
    }

    /// `POST /communications/calls/{call-id}/answer`
    pub async fn answer(&self, call_id: &str) -> Result<Call> {
        self.graph
            .post_empty(&format!("/communications/calls/{call_id}/answer"))
            .await
    }

    /// `POST /communications/calls/{call-id}/mute` — mute yourself.
    pub async fn mute(&self, call_id: &str) -> Result<Call> {
        self.graph
            .post_empty(&format!("/communications/calls/{call_id}/mute"))
            .await
    }

    /// `POST /communications/calls/{call-id}/unmute`
    pub async fn unmute(&self, call_id: &str) -> Result<Call> {
        self.graph
            .post_empty(&format!("/communications/calls/{call_id}/unmute"))
            .await
    }

    /// `DELETE /communications/calls/{call-id}` — hang up.
    pub async fn terminate(&self, call_id: &str) -> Result<()> {
        self.graph
            .delete(&format!("/communications/calls/{call_id}"))
            .await
    }
}
