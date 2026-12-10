use serde::{Deserialize, Serialize};

use crate::api::graph::GraphClient;
use crate::error::Result;

/// A user's presence, as Graph reports it.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPresence {
    #[serde(default)]
    pub id: Option<String>,
    /// `Available`, `Busy`, `DoNotDisturb`, `Away`, `BeRightBack`, ...
    #[serde(default)]
    pub availability: Option<String>,
    /// The activity text ("In a call", "Available", ...).
    #[serde(default)]
    pub activity: Option<String>,
    #[serde(default)]
    pub out_of_office_settings: Option<serde_json::Value>,
}

impl UserPresence {
    /// A short label for the status bar.
    pub fn label(&self) -> String {
        match (self.availability.as_deref(), self.activity.as_deref()) {
            (Some(a), Some(activity)) => format!("{a} ({activity})"),
            (Some(a), None) => a.to_string(),
            (None, Some(activity)) => activity.to_string(),
            (None, None) => "unknown".to_string(),
        }
    }
}

/// The request body of `getPresencesByUserId`.
#[derive(Serialize)]
struct PresenceRequest {
    ids: Vec<String>,
}

/// The response of `getPresencesByUserId`.
#[derive(Deserialize)]
struct PresenceResponse {
    #[serde(default)]
    value: Vec<UserPresence>,
}

/// Presence lookups.
pub struct Presence<'a> {
    graph: &'a GraphClient,
}

impl<'a> Presence<'a> {
    pub const fn new(graph: &'a GraphClient) -> Self {
        Self { graph }
    }

    /// `POST /communications/getPresencesByUserId` — presence for up to
    /// 650 user ids in one call.
    pub async fn for_users(&self, ids: &[String]) -> Result<Vec<UserPresence>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let body = PresenceRequest { ids: ids.to_vec() };
        let resp: PresenceResponse = self
            .graph
            .post("/communications/getPresencesByUserId", &body)
            .await?;
        Ok(resp.value)
    }
}
