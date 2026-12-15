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
            (Some(a), Some(activity)) if a.eq_ignore_ascii_case(activity) => a.to_string(),
            (Some(a), Some(activity)) => format!("{a} ({activity})"),
            (Some(a), None) => a.to_string(),
            (None, Some(activity)) => activity.to_string(),
            (None, None) => "unknown".to_string(),
        }
    }
}

/// One of the states a person can be set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    /// The name a person would say.
    pub name: &'static str,
    /// How the state is shown.
    pub label: &'static str,
    /// The availability Graph expects.
    pub availability: &'static str,
    /// The activity Graph expects.
    pub activity: &'static str,
}

/// The states a person can be set to, and what Graph wants for each.
///
/// `Offline` is the odd one: its activity is `OffWork`.
pub const STATES: &[State] = &[
    State {
        name: "available",
        label: "Available",
        availability: "Available",
        activity: "Available",
    },
    State {
        name: "busy",
        label: "Busy",
        availability: "Busy",
        activity: "Busy",
    },
    State {
        name: "inacall",
        label: "In a call",
        availability: "Busy",
        activity: "InACall",
    },
    State {
        name: "inameeting",
        label: "In a meeting",
        availability: "InAMeeting",
        activity: "InAMeeting",
    },
    State {
        name: "presenting",
        label: "Presenting",
        availability: "Presenting",
        activity: "Presenting",
    },
    State {
        name: "donotdisturb",
        label: "Do not disturb",
        availability: "DoNotDisturb",
        activity: "DoNotDisturb",
    },
    State {
        name: "berightback",
        label: "Be right back",
        availability: "BeRightBack",
        activity: "BeRightBack",
    },
    State {
        name: "away",
        label: "Away",
        availability: "Away",
        activity: "Away",
    },
    State {
        name: "offline",
        label: "Offline",
        availability: "Offline",
        activity: "OffWork",
    },
    State {
        name: "outofoffice",
        label: "Out of office",
        availability: "OutOfOffice",
        activity: "OutOfOffice",
    },
];

/// The state a name asks for.
///
/// The name is matched without case, dashes and underscores, so
/// `do-not-disturb`, `DoNotDisturb` and `donotdisturb` all name the
/// same state.
pub fn state(name: &str) -> Option<(&'static str, &'static str)> {
    let wanted = key(name);
    STATES
        .iter()
        .find(|s| key(s.name) == wanted)
        .map(|s| (s.availability, s.activity))
}

/// The names of the states, for an error that lists them.
pub fn state_names() -> Vec<&'static str> {
    STATES.iter().map(|s| s.name).collect()
}

/// The state a presence stands for, if it is one of them.
///
/// Graph reports an availability and an activity, and the pair says
/// which state it is: `Busy` on its own is the busy state, but `Busy`
/// with `InACall` is the in-a-call one.
pub fn state_for(presence: &str) -> Option<usize> {
    let presence = presence.trim();
    let (availability, activity) = presence.split_once(" (").map_or((presence, ""), |(a, rest)| {
        (a, rest.strip_suffix(')').unwrap_or(rest))
    });
    STATES.iter().position(|s| {
        s.availability.eq_ignore_ascii_case(availability)
            && (activity.is_empty() || s.activity.eq_ignore_ascii_case(activity))
    })
}

/// A name with its case, dashes and underscores dropped.
fn key(name: &str) -> String {
    name.chars()
        .filter(|c: &char| c.is_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// A duration in the shorthand a person would type, as the ISO 8601
/// duration Graph wants: `30m`, `8h`, `1d`.
pub fn duration(text: &str) -> Option<String> {
    let text = text.trim();
    let split = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: u32 = number.trim().parse().ok()?;
    let minutes = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "m" | "min" | "mins" | "minute" | "minutes" => number,
        "h" | "hr" | "hrs" | "hour" | "hours" => number.checked_mul(60)?,
        "d" | "day" | "days" => number.checked_mul(60 * 24)?,
        _ => return None,
    };
    if minutes == 0 {
        return None;
    }
    Some(if minutes % 60 == 0 {
        format!("PT{}H", minutes / 60)
    } else {
        format!("PT{minutes}M")
    })
}

/// The body of `setUserPreferredPresence`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreferredPresence<'a> {
    availability: &'a str,
    activity: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    expiration_duration: Option<&'a str>,
}

/// The body of `setStatusMessage`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusMessageBody<'a> {
    status_message: StatusMessage<'a>,
}

/// The status message itself.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusMessage<'a> {
    message: MessageBody<'a>,
}

/// The text of a status message.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MessageBody<'a> {
    content: &'a str,
    content_type: &'static str,
}

/// A body that says nothing, for the endpoints that take one.
#[derive(Serialize)]
struct EmptyBody {}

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

    /// `POST /users/{id}/presence/setUserPreferredPresence` — set the
    /// status the person chose: available, busy, away, ...
    ///
    /// The duration is an ISO 8601 duration (`PT8H`). Without one,
    /// Graph keeps a busy or do-not-disturb status for a day, and
    /// every other one for a week.
    pub async fn set_preferred(
        &self,
        user_id: &str,
        availability: &str,
        activity: &str,
        duration: Option<&str>,
    ) -> Result<()> {
        let body = PreferredPresence {
            availability,
            activity,
            expiration_duration: duration,
        };
        self.graph
            .post_no_content(
                &format!("/users/{user_id}/presence/setUserPreferredPresence"),
                &body,
            )
            .await
    }

    /// `POST /users/{id}/presence/clearUserPreferredPresence` — the
    /// "Reset status" of Teams.
    pub async fn clear_preferred(&self, user_id: &str) -> Result<()> {
        self.graph
            .post_no_content(
                &format!("/users/{user_id}/presence/clearUserPreferredPresence"),
                &EmptyBody {},
            )
            .await
    }

    /// `POST /users/{id}/presence/setStatusMessage` — the message
    /// under the name, the "heads down until Friday" of Teams.
    pub async fn set_status_message(&self, user_id: &str, text: &str) -> Result<()> {
        let body = StatusMessageBody {
            status_message: StatusMessage {
                message: MessageBody {
                    content: text,
                    content_type: "text",
                },
            },
        };
        self.graph
            .post_no_content(&format!("/users/{user_id}/presence/setStatusMessage"), &body)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presence(availability: &str, activity: &str) -> UserPresence {
        UserPresence {
            id: None,
            availability: Some(availability.into()),
            activity: Some(activity.into()),
            out_of_office_settings: None,
        }
    }

    #[test]
    fn an_activity_that_repeats_the_availability_is_said_once() {
        assert_eq!(presence("Available", "Available").label(), "Available");
        assert_eq!(presence("Busy", "InACall").label(), "Busy (InACall)");
    }

    #[test]
    fn a_state_is_named_the_way_a_person_would_say_it() {
        assert_eq!(state("busy"), Some(("Busy", "Busy")));
        assert_eq!(state("DoNotDisturb"), Some(("DoNotDisturb", "DoNotDisturb")));
        assert_eq!(
            state("do-not-disturb"),
            Some(("DoNotDisturb", "DoNotDisturb"))
        );
        assert_eq!(state("offline"), Some(("Offline", "OffWork")));
        assert_eq!(state("waving"), None);
    }

    #[test]
    fn the_bodies_are_named_the_way_graph_wants_them() {
        let body = PreferredPresence {
            availability: "Busy",
            activity: "Busy",
            expiration_duration: Some("PT8H"),
        };
        let json = serde_json::to_value(&body).unwrap_or_default();
        assert_eq!(
            json.get("expirationDuration").and_then(|v| v.as_str()),
            Some("PT8H")
        );
        assert!(json.get("expiration_duration").is_none());

        let body = StatusMessageBody {
            status_message: StatusMessage {
                message: MessageBody {
                    content: "heads down",
                    content_type: "text",
                },
            },
        };
        let json = serde_json::to_value(&body).unwrap_or_default();
        assert_eq!(
            json.pointer("/statusMessage/message/content")
                .and_then(|v| v.as_str()),
            Some("heads down")
        );
        assert_eq!(
            json.pointer("/statusMessage/message/contentType")
                .and_then(|v| v.as_str()),
            Some("text")
        );
    }

    #[test]
    fn a_presence_says_which_state_it_is() {
        assert_eq!(state_for("Away"), state_for("away"));
        assert_eq!(
            STATES.get(state_for("Away").unwrap_or(0)).map(|s| s.name),
            Some("away")
        );
        assert_eq!(
            STATES.get(state_for("Busy (InACall)").unwrap_or(0)).map(|s| s.name),
            Some("inacall")
        );
        assert_eq!(
            STATES.get(state_for("Offline (OffWork)").unwrap_or(0)).map(|s| s.name),
            Some("offline")
        );
        assert_eq!(state_for("PresenceUnknown"), None);
    }

    #[test]
    fn every_state_has_a_label_and_a_graph_pair() {
        for entry in STATES {
            assert_ne!(entry.name, "");
            assert_ne!(entry.label, "");
            assert_ne!(entry.availability, "");
            assert_ne!(entry.activity, "");
            assert_eq!(
                state(entry.name),
                Some((entry.availability, entry.activity))
            );
        }
    }

    #[test]
    fn a_duration_is_read_the_way_a_person_would_say_it() {
        assert_eq!(duration("30m").as_deref(), Some("PT30M"));
        assert_eq!(duration("8h").as_deref(), Some("PT8H"));
        assert_eq!(duration("1d").as_deref(), Some("PT24H"));
        assert_eq!(duration("45").as_deref(), Some("PT45M"));
        assert_eq!(duration("soon"), None);
        assert_eq!(duration("0m"), None);
    }
}
