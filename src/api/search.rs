//! The search API: the people, and the messages of the chats.
//!
//! Graph answers both with one call. The request says what kind of
//! thing is wanted, and the answer carries the hits: a person, or a
//! message and where it was written.
//!
//! Both are asked on the beta endpoint, which is where the person
//! search and the message search are documented. The message search
//! needs `Chat.Read`, the person search `People.Read`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::api::graph::GraphClient;
use crate::error::Result;

/// How many hits to ask for at once.
const MAX_HITS: usize = 25;

/// The kind of thing a search is for.
const PERSON: &str = "person";
/// The kind of thing a search is for.
const CHAT_MESSAGE: &str = "chatMessage";

/// The search API.
pub struct Search<'a> {
    graph: &'a GraphClient,
}

impl<'a> Search<'a> {
    /// Builds a search over a Graph client.
    pub const fn new(graph: &'a GraphClient) -> Self {
        Self { graph }
    }

    /// The people who match `query`.
    ///
    /// The search is the one Graph offers for people: it ranks them
    /// by how much the signed-in person works with them, so the people
    /// you know come first.
    pub async fn people(&self, query: &str) -> Result<Vec<Person>> {
        let hits = self.hits(&[PERSON], query).await?;
        Ok(hits
            .into_iter()
            .filter_map(|hit| serde_json::from_value(hit.resource).ok())
            .collect())
    }

    /// The messages that match `query`.
    ///
    /// The search covers the body of the messages and the files in
    /// them, across every chat and channel the person is in.
    pub async fn messages(&self, query: &str) -> Result<Vec<MessageHit>> {
        let hits = self.hits(&[CHAT_MESSAGE], query).await?;
        Ok(hits
            .into_iter()
            .filter_map(|hit| {
                serde_json::from_value::<MessageHit>(hit.resource)
                    .ok()
                    .map(|mut message| {
                        message.summary = hit.summary;
                        message
                    })
            })
            .collect())
    }

    /// The hits of one search, whatever kind of thing was asked for.
    async fn hits(&self, kinds: &[&'static str], query: &str) -> Result<Vec<Hit>> {
        let request = QueryRequest {
            requests: vec![SearchQuery {
                entity_types: kinds.to_vec(),
                query: QueryString {
                    query_string: query.to_string(),
                },
                from: 0,
                size: MAX_HITS,
            }],
        };
        let answer: SearchResponse = self.graph.post("/search/query", &request).await?;
        Ok(answer
            .value
            .into_iter()
            .flat_map(|result| result.hits_containers)
            .flat_map(|container| container.hits)
            .collect())
    }
}

/// One search, and what it is for.
#[derive(Debug, Serialize)]
struct QueryRequest {
    requests: Vec<SearchQuery>,
}

/// One search.
#[derive(Debug, Serialize)]
struct SearchQuery {
    #[serde(rename = "entityTypes")]
    entity_types: Vec<&'static str>,
    query: QueryString,
    from: usize,
    size: usize,
}

/// What to look for.
#[derive(Debug, Serialize)]
struct QueryString {
    #[serde(rename = "queryString")]
    query_string: String,
}

/// The answer to one search.
#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    value: Vec<SearchResult>,
}

/// What one search found.
#[derive(Debug, Deserialize)]
struct SearchResult {
    #[serde(default, rename = "hitsContainers")]
    hits_containers: Vec<HitsContainer>,
}

/// The hits of one search.
#[derive(Debug, Deserialize)]
struct HitsContainer {
    #[serde(default)]
    hits: Vec<Hit>,
}

/// One hit: the thing itself, and the line of text around it.
#[derive(Debug, Deserialize)]
struct Hit {
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    resource: serde_json::Value,
}

/// A person, as the search finds them.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Person {
    /// The name they are known by.
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(rename = "givenName", default)]
    pub given_name: String,
    #[serde(rename = "surname", default)]
    pub surname: String,
    /// What they do.
    #[serde(rename = "jobTitle", default)]
    pub job_title: String,
    /// Which part of the business they are in.
    #[serde(default)]
    pub department: String,
    /// Where they sit.
    #[serde(rename = "officeLocation", default)]
    pub office_location: String,
    /// The address they are at in the directory.
    #[serde(rename = "userPrincipalName", default)]
    pub user_principal_name: String,
    /// The addresses they are at.
    #[serde(rename = "emailAddresses", default)]
    pub email_addresses: Vec<EmailAddress>,
    /// The numbers they answer on.
    #[serde(default)]
    pub phones: Vec<Phone>,
}

impl Person {
    /// What to show for this person: their name, or the address when
    /// there is no name.
    #[must_use]
    pub fn label(&self) -> &str {
        if self.display_name.is_empty() {
            &self.user_principal_name
        } else {
            &self.display_name
        }
    }

    /// The address to reach them at.
    #[must_use]
    pub fn address(&self) -> &str {
        self.email_addresses
            .first()
            .map_or(&self.user_principal_name, |email| &email.address)
    }

    /// The number to reach them on, when they have given one.
    #[must_use]
    pub fn number(&self) -> Option<&str> {
        self.phones.first().map(|phone| phone.number.as_str())
    }
}

/// One of the addresses a person is at.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EmailAddress {
    /// The address itself.
    #[serde(default)]
    pub address: String,
}

/// One of the numbers a person answers on.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Phone {
    /// What kind of number it is.
    #[serde(rename = "type", default)]
    pub kind: String,
    /// The number itself.
    #[serde(default)]
    pub number: String,
}

/// A message the search found.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MessageHit {
    /// The id of the message.
    #[serde(default)]
    pub id: String,
    /// The chat it was written in.
    #[serde(rename = "chatId", default)]
    pub chat_id: Option<String>,
    /// When it was written.
    #[serde(rename = "createdDateTime", default)]
    pub created_at: Option<Timestamp>,
    /// What was written.
    #[serde(default)]
    pub body: Option<Body>,
    /// Who wrote it.
    #[serde(default)]
    pub from: Option<From>,
    /// Where it can be read in the browser.
    #[serde(rename = "webLink", default)]
    pub web_link: Option<String>,
    /// The line of text around the match, when the search gives one.
    #[serde(default)]
    pub summary: Option<String>,
}

impl MessageHit {
    /// Who wrote it.
    ///
    /// The search names the author in one of two ways, so both are
    /// read: the person of a Teams message, and the address of an
    /// Outlook one.
    #[must_use]
    pub fn author(&self) -> &str {
        let Some(from) = &self.from else {
            return "";
        };
        if let Some(user) = &from.user {
            return &user.display_name;
        }
        from.email_address
            .as_ref()
            .map_or("", |email| email.name.as_str())
    }

    /// The text of the message, without the tags it is written in.
    #[must_use]
    pub fn text(&self) -> String {
        self.body.as_ref().map_or_else(String::new, Body::plain)
    }
}

/// What a message says.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Body {
    /// Whether it is written in html.
    #[serde(rename = "contentType", default)]
    pub content_type: String,
    /// The message itself.
    #[serde(default)]
    pub content: String,
}

impl Body {
    /// The message as plain text.
    ///
    /// The body is html, and the search does not strip it. The tags
    /// are taken out here rather than by the service, so what is shown
    /// is what the message says and not what it is written in.
    #[must_use]
    pub fn plain(&self) -> String {
        if self.content_type.eq_ignore_ascii_case("text") {
            return self.content.clone();
        }
        let mut out = String::with_capacity(self.content.len());
        let mut inside = false;
        for c in self.content.chars() {
            match c {
                '<' => inside = true,
                '>' => inside = false,
                _ if !inside => out.push(c),
                _ => {}
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// Who wrote a message.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct From {
    /// The address it came from, when it came from one.
    #[serde(rename = "emailAddress", default)]
    pub email_address: Option<EmailName>,
    /// The person it came from, when it came from one.
    #[serde(default)]
    pub user: Option<UserRef>,
}

/// A name and the address it goes with.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct EmailName {
    /// The name.
    #[serde(default)]
    pub name: String,
    /// The address.
    #[serde(default)]
    pub address: String,
}

/// The person a message came from.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UserRef {
    /// Their id.
    #[serde(default)]
    pub id: String,
    /// The name they are known by.
    #[serde(rename = "displayName", default)]
    pub display_name: String,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    use crate::testkit::{Always, OrDie, block_on, first_request, recording};

    fn client(base: &str) -> GraphClient {
        GraphClient::new(base, Arc::new(Always)).or_die("a client")
    }

    #[test]
    fn a_person_search_asks_for_people() {
        let (base, asked) = recording(
            r##"{"value":[{"hitsContainers":[{"hits":[{"resource":{"@odata.type":"#microsoft.graph.person","displayName":"Ada Lovelace","emailAddresses":[{"address":"ada@example.com"}]}}]}]}]}"##,
        );
        let graph = client(&base);
        let people = block_on(Search::new(&graph).people("ada")).or_die("the people are read");

        assert_eq!(people.len(), 1);
        let person = people.first().or_die("a person");
        assert_eq!(person.label(), "Ada Lovelace");
        assert_eq!(person.address(), "ada@example.com");

        let request = first_request(&asked);
        assert!(request.starts_with("POST /search/query "), "{request}");
        assert!(request.contains(r#""entityTypes":["person"]"#), "{request}");
        assert!(request.contains(r#""queryString":"ada""#), "{request}");
    }

    #[test]
    fn a_message_search_asks_for_messages() {
        let (base, asked) = recording(
            r#"{"value":[{"hitsContainers":[{"hits":[{"summary":"...the TDF account","resource":{"@odata.type":"microsoft.graph.chatMessage","id":"m1","chatId":"c1","createdDateTime":"2022-07-14T07:01:01Z","from":{"emailAddress":{"name":"Goncalo Torres","address":"g@example.com"}}}}]}]}]}"#,
        );
        let graph = client(&base);
        let messages = block_on(Search::new(&graph).messages("test")).or_die("the hits are read");

        assert_eq!(messages.len(), 1);
        let message = messages.first().or_die("a message");
        assert_eq!(message.id, "m1");
        assert_eq!(message.chat_id.as_deref(), Some("c1"));
        assert_eq!(message.summary.as_deref(), Some("...the TDF account"));

        let request = first_request(&asked);
        assert!(
            request.contains(r#""entityTypes":["chatMessage"]"#),
            "{request}"
        );
        assert!(request.contains(r#""queryString":"test""#), "{request}");
    }

    #[test]
    fn a_body_of_html_is_read_as_text() {
        let body = Body {
            content_type: "html".into(),
            content: "<p>Hello <b>there</b></p>".into(),
        };
        assert_eq!(body.plain(), "Hello there");
    }

    #[test]
    fn a_body_of_plain_text_is_left_alone() {
        let body = Body {
            content_type: "text".into(),
            content: "Hello there".into(),
        };
        assert_eq!(body.plain(), "Hello there");
    }
}
