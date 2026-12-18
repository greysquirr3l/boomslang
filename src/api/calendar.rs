//! The calendar of the signed-in person.
//!
//! The calendar keeps its times in the zone they were written in, so
//! the request asks for them in UTC: a chat client wants the moment,
//! not the wall clock in someone else's office.
//!
//! The calendar is read through `calendarView`, which is the view of
//! the meetings in a window of time rather than a list of the events
//! of the calendar.

use jiff::Timestamp;
use serde::Deserialize;

use crate::api::graph::GraphClient;
use crate::error::Result;

/// The fields the client asks for. The rest of an event is more than
/// a chat needs.
const FIELDS: &str = "id,subject,bodyPreview,start,end,location,organizer,isOnlineMeeting,onlineMeeting,responseStatus";

/// The calendar of the signed-in person.
pub struct Calendar<'a> {
    graph: &'a GraphClient,
}

impl<'a> Calendar<'a> {
    /// Builds a calendar over a Graph client.
    pub const fn new(graph: &'a GraphClient) -> Self {
        Self { graph }
    }

    /// The events between two moments.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn events(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Event>> {
        // The query is built before the request, and the builder is
        // dropped: it cannot be held across the wait.
        let path = {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query.append_pair("startDateTime", &from.to_string());
            query.append_pair("endDateTime", &to.to_string());
            query.append_pair("$select", FIELDS);
            format!("/me/calendarView?{}", query.finish())
        };
        let page: Page<Event> = self.graph.get_in_utc(&path).await?;
        Ok(page.value)
    }
}

/// A page of results.
#[derive(Debug, Deserialize)]
struct Page<T> {
    #[serde(default)]
    value: Vec<T>,
}

/// A meeting, or a block of time on the calendar.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Event {
    /// The id of the event.
    #[serde(default)]
    pub id: String,
    /// What it is called.
    #[serde(default)]
    pub subject: Option<String>,
    /// The first words of what it says.
    #[serde(rename = "bodyPreview", default)]
    pub preview: Option<String>,
    /// When it starts.
    #[serde(default)]
    pub start: Option<EventTime>,
    /// When it ends.
    #[serde(default)]
    pub end: Option<EventTime>,
    /// Where it is.
    #[serde(default)]
    pub location: Option<Place>,
    /// Who called it.
    #[serde(default)]
    pub organizer: Option<Organizer>,
    /// Whether it can be joined from the terminal.
    #[serde(rename = "isOnlineMeeting", default)]
    pub is_online_meeting: Option<bool>,
    /// Where to join it.
    #[serde(default)]
    pub online_meeting: Option<OnlineMeeting>,
    /// How the person answered.
    #[serde(rename = "responseStatus", default)]
    pub response_status: Option<ResponseStatus>,
}

impl Event {
    /// What to show for this event: its name, or a word for it when it
    /// has none.
    #[must_use]
    pub fn label(&self) -> &str {
        self.subject.as_deref().unwrap_or("(no subject)")
    }

    /// The moment it starts.
    #[must_use]
    pub fn begins(&self) -> Option<Timestamp> {
        self.start.as_ref().and_then(EventTime::instant)
    }

    /// The moment it ends.
    #[must_use]
    pub fn ends(&self) -> Option<Timestamp> {
        self.end.as_ref().and_then(EventTime::instant)
    }

    /// Where to join it, when it can be joined.
    #[must_use]
    pub fn join_url(&self) -> Option<&str> {
        self.online_meeting
            .as_ref()
            .map(|meeting| meeting.join_url.as_str())
    }

    /// Whether the person has said they will be there.
    #[must_use]
    pub fn is_accepted(&self) -> bool {
        self.response_status
            .as_ref()
            .is_some_and(|status| status.response.eq_ignore_ascii_case("accepted"))
    }
}

/// A time, and the zone it is written in.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EventTime {
    /// The wall clock, without a zone.
    #[serde(rename = "dateTime", default)]
    pub date_time: String,
    /// The zone it is written in.
    #[serde(default)]
    pub time_zone: Option<String>,
}

impl EventTime {
    /// The moment it is.
    ///
    /// The request asks for UTC, so the zone is normally that. A zone
    /// that is not one this machine knows is read as UTC rather than
    /// dropped: a meeting an hour out is better than no meeting.
    #[must_use]
    pub fn instant(&self) -> Option<Timestamp> {
        let naive = jiff::fmt::temporal::DateTimeParser::new()
            .parse_datetime(self.date_time.trim())
            .ok()?;
        let zone = self
            .time_zone
            .as_deref()
            .and_then(|name| jiff::tz::TimeZone::get(name).ok())
            .unwrap_or(jiff::tz::TimeZone::UTC);
        naive
            .to_zoned_datetime(zone)
            .ok()
            .map(|zoned| zoned.timestamp())
    }
}

/// Where an event is.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Place {
    /// What it says.
    #[serde(rename = "displayName", default)]
    pub display_name: Option<String>,
}

/// Who called an event.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Organizer {
    /// The address they are at.
    #[serde(rename = "emailAddress", default)]
    pub email_address: Option<Address>,
}

/// An address, and the name it goes with.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Address {
    /// The name.
    #[serde(default)]
    pub name: Option<String>,
    /// The address.
    #[serde(default)]
    pub address: Option<String>,
}

/// Where to join an online meeting.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct OnlineMeeting {
    /// The address of the meeting.
    #[serde(rename = "joinUrl", default)]
    pub join_url: String,
}

/// How the person answered.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ResponseStatus {
    /// The answer: accepted, declined, tentative or none.
    #[serde(default)]
    pub response: String,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    use crate::testkit::{Always, OrDie, block_on, first_request, recording};

    #[test]
    fn the_calendar_is_asked_for_in_utc() {
        let (base, asked) = recording(
            r#"{"value":[{"id":"e1","subject":"Weekly sync","start":{"dateTime":"2026-12-14T09:00:00.0000000","timeZone":"UTC"},"organizer":{"emailAddress":{"name":"Ada","address":"ada@example.com"}}}]}"#,
        );
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let from = Timestamp::now();
        let to = from + jiff::SignedDuration::from_secs(3600);
        let events = block_on(Calendar::new(&graph).events(from, to)).or_die("the events are read");

        assert_eq!(events.len(), 1);
        let event = events.first().or_die("an event");
        assert_eq!(event.label(), "Weekly sync");
        assert!(event.begins().is_some());

        let request = first_request(&asked);
        assert!(request.starts_with("GET /me/calendarView?"), "{request}");
        assert!(request.contains("outlook.timezone"), "{request}");
    }

    #[test]
    fn a_time_in_utc_is_a_moment() {
        let time = EventTime {
            date_time: "2026-12-14T09:00:00.0000000".into(),
            time_zone: Some("UTC".into()),
        };
        assert_eq!(
            time.instant().map(|at| at.to_string()),
            Some("2026-12-14T09:00:00Z".to_string())
        );
    }

    #[test]
    fn a_time_in_a_zone_this_machine_knows_is_read_in_it() {
        let time = EventTime {
            date_time: "2026-12-14T09:00:00".into(),
            time_zone: Some("Europe/London".into()),
        };
        assert_eq!(
            time.instant().map(|at| at.to_string()),
            Some("2026-12-14T09:00:00Z".to_string())
        );
    }

    #[test]
    fn a_zone_this_machine_does_not_know_is_read_as_utc() {
        let time = EventTime {
            date_time: "2026-12-14T09:00:00".into(),
            time_zone: Some("Pacific Standard Time".into()),
        };
        assert_eq!(
            time.instant().map(|at| at.to_string()),
            Some("2026-12-14T09:00:00Z".to_string())
        );
    }

    #[test]
    fn a_time_that_is_not_a_time_is_nothing() {
        let time = EventTime {
            date_time: "not a time".into(),
            time_zone: None,
        };
        assert_eq!(time.instant(), None);
    }
}
