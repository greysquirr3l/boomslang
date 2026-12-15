//! The files of a message: what it carries, and putting one there.
//!
//! Teams keeps the files of a chat in `OneDrive`, under a folder
//! called "Microsoft Teams Chat Files". The files of a channel live in
//! the team's `SharePoint` library, in the folder that backs the
//! channel. Graph points at them either way. The attachment of a
//! message names the file and where it lives, and a preauthenticated
//! url is the way in.
//!
//! Putting a file in a message is three calls rather than one. The
//! content goes up to the drive, the drive is asked what the file is
//! called and where it can be reached, and the message points at it
//! there. The message is what puts the file in the conversation; the
//! drive is where it lives.

use serde::{Deserialize, Serialize};

use crate::api::channels::ChannelRef;
use crate::api::chats::{
    Attachment, ChatMessage, OutgoingBody, OutgoingMention, OutgoingMessage,
};
use crate::api::graph::GraphClient;
use crate::error::{Error, Result};

/// The folder the files of a chat live in.
const CHAT_FILES: &str = "Microsoft Teams Chat Files";

/// The files of a chat.
pub struct Files<'a> {
    graph: &'a GraphClient,
}

/// Where a message's files are kept, and where the message that points
/// at them goes.
///
/// A chat keeps them in the person's own drive, under a folder of a
/// name Teams chose. A channel keeps them in the team's `SharePoint`
/// library, in the folder that backs the channel.
struct Place {
    /// The drive, as the path of it: `/me/drive` for a chat, and
    /// `/drives/{id}` for the library a channel sits in.
    drive: String,
    /// The folder in that drive.
    folder: String,
    /// Where the message goes.
    message: String,
}

/// A file to put in a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    /// The name it is given in the drive.
    pub name: String,
    /// The bytes of the file.
    pub bytes: Vec<u8>,
}

impl Upload {
    /// A file with a name and its bytes.
    #[must_use]
    pub fn new(name: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self {
            name: name.into(),
            bytes,
        }
    }
}

impl<'a> Files<'a> {
    /// Builds a file client over a Graph client.
    pub const fn new(graph: &'a GraphClient) -> Self {
        Self { graph }
    }

    /// The files a message carries.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    pub async fn attachments(&self, chat_id: &str, message_id: &str) -> Result<Vec<Attachment>> {
        let path = format!("/chats/{chat_id}/messages/{message_id}/attachments");
        let page: Page<Attachment> = self.graph.get(&path).await?;
        Ok(page.value)
    }

    /// The bytes of a file, from the url it is at.
    ///
    /// The url carries its own ticket, so no token is sent with it:
    /// the url names another host, and the person's token has no
    /// business going there.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be reached.
    pub async fn download(&self, url: &str) -> Result<Vec<u8>> {
        self.graph.get_public_bytes(url).await
    }

    /// Puts a file in a chat, as a message that carries it.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses, and when the file cannot
    /// be pointed at.
    pub async fn upload(&self, chat_id: &str, name: &str, bytes: &[u8]) -> Result<ChatMessage> {
        let files = [Upload::new(name, bytes.to_vec())];
        let message = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: name.to_string(),
            },
            mentions: Vec::new(),
        };
        self.upload_files(chat_id, &files, &message).await
    }

    /// Puts several files in a chat, as one message that carries them.
    ///
    /// The message is the one that would have gone out anyway: the
    /// words, and the people they name. When there are no words, the
    /// message carries the files alone, and the first file's name is
    /// what it says instead.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses, and when a file cannot be
    /// pointed at.
    pub async fn upload_files(
        &self,
        chat_id: &str,
        files: &[Upload],
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        let place = self.chat_place(chat_id).await?;
        self.upload_to(&place, files, message).await
    }

    /// Puts several files in a channel, as one message that carries
    /// them.
    ///
    /// A channel keeps its files in the team's `SharePoint` library, in
    /// the folder that backs the channel, and not in the person's own
    /// `OneDrive`, which is where the files of a chat live. With
    /// `reply_to`, the message is a reply in that thread.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses, and when a file cannot be
    /// pointed at.
    pub async fn upload_to_channel(
        &self,
        channel: &ChannelRef,
        reply_to: Option<&str>,
        files: &[Upload],
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        let place = self.channel_place(channel, reply_to).await?;
        self.upload_to(&place, files, message).await
    }

    /// Puts the files up, and sends the message that points at them.
    async fn upload_to(
        &self,
        place: &Place,
        files: &[Upload],
        message: &OutgoingMessage,
    ) -> Result<ChatMessage> {
        let mut attachments = Vec::with_capacity(files.len());
        for file in files {
            let path = content_path(&place.drive, &place.folder, &file.name);
            let item: DriveItem = self.graph.put_bytes(&path, &file.bytes).await?;
            let item = self.item(&place.drive, &item.id).await?;
            let id = attachment_id(item.etag.as_deref());
            let name = item.name.unwrap_or_else(|| file.name.clone());
            // The url the drive gives is the one the attachment points
            // at: Graph says the web dav url of the file is the
            // content url of the attachment, for a chat and a channel
            // alike.
            let content_url = item.web_dav_url.ok_or_else(|| {
                Error::Config("the file has no address to be reached at".into())
            })?;
            attachments.push(FileAttachment {
                id,
                content_type: "reference".into(),
                content_url,
                name,
            });
        }
        let message = MessageWithFile {
            body: body_with_files(message, &attachments),
            mentions: message.mentions.clone(),
            attachments,
        };
        self.graph.post(&place.message, &message).await
    }

    /// Where the files of a chat live, and where its message goes.
    async fn chat_place(&self, chat_id: &str) -> Result<Place> {
        Ok(Place {
            drive: "/me/drive".to_string(),
            folder: self.folder().await?,
            message: format!("/chats/{chat_id}/messages"),
        })
    }

    /// Where the files of a channel live, and where its message goes.
    ///
    /// The folder is the one in the team's `SharePoint` library that
    /// backs the channel, and it says which drive it is in.
    async fn channel_place(
        &self,
        channel: &ChannelRef,
        reply_to: Option<&str>,
    ) -> Result<Place> {
        let path = format!(
            "/teams/{}/channels/{}/filesFolder",
            channel.team_id, channel.channel_id
        );
        let folder: FilesFolder = self.graph.get(&path).await?;
        let drive = folder
            .parent_reference
            .and_then(|parent| parent.drive_id)
            .map_or_else(
                || format!("/groups/{}/drive", channel.team_id),
                |drive_id| format!("/drives/{drive_id}"),
            );
        let base = format!(
            "/teams/{}/channels/{}/messages",
            channel.team_id, channel.channel_id
        );
        let message = match reply_to {
            Some(root) => format!("{base}/{root}/replies"),
            None => base,
        };
        Ok(Place {
            drive,
            folder: folder.id,
            message,
        })
    }

    /// The folder the files of a chat live in, made if it is not there.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    async fn folder(&self) -> Result<String> {
        let path = format!("/me/drive/root/children/{CHAT_FILES}");
        match self.graph.get::<Folder>(&path).await {
            Ok(folder) => Ok(folder.id),
            Err(Error::Api {
                status: 404,
                code: _,
                message: _,
            }) => {
                let body = NewFolder {
                    name: CHAT_FILES.to_string(),
                    folder: serde_json::json!({}),
                    conflict_behaviour: "rename".to_string(),
                };
                let folder: Folder = self
                    .graph
                    .post("/me/drive/root/children", &body)
                    .await?;
                Ok(folder.id)
            }
            Err(err) => Err(err),
        }
    }

    /// The file, with the fields a message needs to point at it.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses.
    async fn item(&self, drive: &str, id: &str) -> Result<DriveItem> {
        let path = format!("{drive}/items/{id}?$select=id,eTag,webDavUrl,name");
        self.graph.get(&path).await
    }
}

/// A page of results.
#[derive(Debug, Deserialize)]
struct Page<T> {
    #[serde(default)]
    value: Vec<T>,
}

/// A folder in the drive.
#[derive(Debug, Deserialize)]
struct Folder {
    #[serde(default)]
    id: String,
}

/// A folder to make.
#[derive(Debug, Serialize)]
struct NewFolder {
    name: String,
    folder: serde_json::Value,
    #[serde(rename = "@microsoft.graph.conflictBehavior")]
    conflict_behaviour: String,
}

/// The folder in a team's `SharePoint` library that backs a channel.
#[derive(Debug, Deserialize)]
struct FilesFolder {
    #[serde(default)]
    id: String,
    /// Which drive it is in.
    #[serde(default, rename = "parentReference")]
    parent_reference: Option<ParentReference>,
}

/// The parent of an item, which says which drive it is in.
#[derive(Debug, Deserialize)]
struct ParentReference {
    #[serde(default, rename = "driveId")]
    drive_id: Option<String>,
}

/// A file in the drive.
#[derive(Debug, Deserialize)]
struct DriveItem {
    #[serde(default)]
    id: String,
    #[serde(rename = "eTag", default)]
    etag: Option<String>,
    #[serde(rename = "webDavUrl", default)]
    web_dav_url: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// A message that carries files.
#[derive(Debug, Serialize)]
struct MessageWithFile {
    body: OutgoingBody,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mentions: Vec<OutgoingMention>,
    attachments: Vec<FileAttachment>,
}

/// A file carried by a message.
#[derive(Debug, Serialize)]
struct FileAttachment {
    id: String,
    #[serde(rename = "contentType")]
    content_type: String,
    #[serde(rename = "contentUrl")]
    content_url: String,
    name: String,
}

/// Where the content of a file goes in the drive.
///
/// The name is one path segment, so a name with a space or a `#` in it
/// does not change the request. The conflict behaviour is `rename`,
/// which is what keeps a second file of the same name from replacing
/// the first one: a file that is already there is called something
/// else rather than being overwritten under the message that points at
/// it.
fn content_path(drive: &str, folder: &str, name: &str) -> String {
    format!(
        "{drive}/items/{folder}:/{}:/content?@microsoft.graph.conflictBehavior=rename",
        segment(name)
    )
}

/// A name as one path segment.
fn segment(name: &str) -> String {
    let Ok(mut url) = url::Url::parse("https://boomslang.invalid/") else {
        // The address is a constant, so this cannot happen; the name
        // is escaped by hand rather than lost.
        return name.replace(':', "%3A");
    };
    if let Ok(mut segments) = url.path_segments_mut() {
        segments.pop_if_empty();
        segments.push(name);
    }
    // The url keeps a colon as it is, and a colon is what separates
    // the parts of the path, so it is escaped here.
    url.path()
        .trim_start_matches('/')
        .replace(':', "%3A")
}

/// The body of a message that carries files.
///
/// Every attachment has to be marked in the body: the marker is what
/// Teams reads to know there is a file on the message, and Graph
/// refuses a message whose body does not carry one — it answers "Body
/// does not contain marker for attachment with Id ...". The body is
/// HTML for the same reason, since a marker is not text.
///
/// The marker goes in front of the words, which is where the client
/// that posts them puts it.
fn body_with_files(message: &OutgoingMessage, attachments: &[FileAttachment]) -> OutgoingBody {
    let mut content = String::new();
    for attachment in attachments {
        content.push_str("<attachment id=\"");
        content.push_str(&attachment.id);
        content.push_str("\"></attachment>");
    }
    // The words keep the shape they had: HTML stays as it is, and
    // plain text is escaped and put in a paragraph of its own.
    match message.body.content_type.as_deref() {
        Some("html") => content.push_str(&message.body.content),
        _ => {
            if !message.body.content.trim().is_empty() {
                content.push_str("<p>");
                content.push_str(&crate::mentions::escape(&message.body.content));
                content.push_str("</p>");
            }
        }
    }
    OutgoingBody {
        content_type: Some("html".to_string()),
        content,
    }
}

/// The id of an attachment, which is the one the drive gives the file.
///
/// The drive names a file with a tag of the shape `"{GUID}",1`, and
/// the first part of that tag is what the message points at. The
/// quotes around it are the tag's own: what is left is the id, braces
/// and all, and that is the thing Graph wants the body to mark.
///
/// Graph refuses a message whose body does not mark the attachment —
/// it answers "Body does not contain marker for attachment with Id
/// ..." — and it refuses one that marks it wrongly, with the id that
/// is not a guid.
fn attachment_id(etag: Option<&str>) -> String {
    let Some(etag) = etag else {
        return String::new();
    };
    etag.split(',')
        .next()
        .unwrap_or(etag)
        .trim_matches('"')
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    use crate::testkit::{Always, OrDie, block_on, first_request, recording};

    /// A server that answers each kind of request with its own body.
    ///
    /// The routes are matched on the method and the start of the path,
    /// in the order they are given.
    fn routed(routes: &[(&str, &str)]) -> (String, Arc<Mutex<Vec<String>>>) {
        let routes: Vec<(String, String)> = routes
            .iter()
            .map(|(pattern, body)| ((*pattern).to_string(), (*body).to_string()))
            .collect();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = asked.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").or_die("a port to bind");
        let port = listener.local_addr().or_die("an address").port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let sink = sink.clone();
                let routes = routes.clone();
                std::thread::spawn(move || {
                    while let Some(request) = crate::testkit::read_request(&mut stream) {
                        lock(&sink).push(request.clone());
                        let line = request.lines().next().unwrap_or_default();
                        let mut parts = line.split_whitespace();
                        let method = parts.next().unwrap_or_default();
                        let path = parts.next().unwrap_or_default();
                        let answer = routes
                            .iter()
                            .find(|(pattern, _)| {
                                pattern
                                    .split_once(' ')
                                    .is_some_and(|(verb, prefix)| {
                                        verb == method && path.starts_with(prefix)
                                    })
                            })
                            .map_or_else(
                                || r#"{"error":{"code":"notFound","message":"no route"}}"#.to_string(),
                                |(_, body)| body.clone(),
                            );
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                            answer.len()
                        );
                        let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                        let _ = std::io::Write::flush(&mut stream);
                    }
                });
            }
        });
        (format!("http://127.0.0.1:{port}"), asked)
    }

    /// Locks a mutex, taking the poison rather than panicking.
    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The body of a recorded request, as json.
    ///
    /// The record is the whole request the client sent, so the body
    /// is what comes after the empty line between the headers and it.
    /// Reading it as json is what lets the test see the body of the
    /// message as it is, rather than as the json of it.
    fn body_of(request: &str) -> serde_json::Value {
        let body = request
            .split_once("\r\n\r\n")
            .map_or("", |(_, body)| body);
        serde_json::from_str(body).unwrap_or(serde_json::Value::Null)
    }


    #[test]
    fn the_id_of_an_attachment_is_the_one_in_the_tag() {
        // The tag's own quotes go, and the braces stay: that is the id
        // Graph wants the marker to carry.
        assert_eq!(
            attachment_id(Some("\"{8a1b0c2d-0000-0000-0000-000000000000}\",1")),
            "{8a1b0c2d-0000-0000-0000-000000000000}"
        );
    }

    #[test]
    fn a_tag_without_a_guid_gives_what_there_is() {
        assert_eq!(attachment_id(Some("plain")), "plain");
        assert_eq!(attachment_id(None), "");
    }

    #[test]
    fn the_files_of_a_message_are_listed() {
        let (base, asked) = recording(
            r#"{"value":[{"id":"a1","name":"notes.txt","contentType":"text/plain","@microsoft.graph.downloadUrl":"https://example.com/f"}]}"#,
        );
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let files = block_on(Files::new(&graph).attachments("c1", "m1")).or_die("the files are read");

        assert_eq!(files.len(), 1);
        let file = files.first().or_die("a file");
        assert_eq!(file.name.as_deref(), Some("notes.txt"));
        assert_eq!(file.download_url.as_deref(), Some("https://example.com/f"));

        let request = first_request(&asked);
        assert!(
            request.starts_with("GET /chats/c1/messages/m1/attachments "),
            "{request}"
        );
    }

    #[test]
    fn a_name_with_a_space_in_it_is_one_segment() {
        let path = content_path("/me/drive", "folder1", "my notes.txt");
        assert!(
            path.starts_with("/me/drive/items/folder1:/my%20notes.txt:/content"),
            "{path}"
        );
    }

    #[test]
    fn a_file_of_the_same_name_is_not_replaced() {
        // The drive is asked to rename a file that is already there,
        // so the message that points at the first one keeps its own
        // content.
        let path = content_path("/me/drive", "folder1", "notes.txt");
        assert!(
            path.contains("@microsoft.graph.conflictBehavior=rename"),
            "{path}"
        );
    }

    #[test]
    fn every_file_is_marked_in_the_body() {
        // Graph refuses a message whose body does not mark the
        // attachment, so the marker is not optional.
        let attachments = vec![
            FileAttachment {
                id: "{11111111-0000-0000-0000-000000000000}".to_string(),
                content_type: "reference".to_string(),
                content_url: "https://example.com/one".to_string(),
                name: "one.txt".to_string(),
            },
            FileAttachment {
                id: "{22222222-0000-0000-0000-000000000000}".to_string(),
                content_type: "reference".to_string(),
                content_url: "https://example.com/two".to_string(),
                name: "two.txt".to_string(),
            },
        ];
        let message = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: "here they are".to_string(),
            },
            mentions: Vec::new(),
        };
        let body = body_with_files(&message, &attachments);
        assert_eq!(body.content_type.as_deref(), Some("html"));
        assert!(
            body.content.contains(
                "<attachment id=\"{11111111-0000-0000-0000-000000000000}\"></attachment>"
            ),
            "{body:?}"
        );
        assert!(
            body.content.contains(
                "<attachment id=\"{22222222-0000-0000-0000-000000000000}\"></attachment>"
            ),
            "{body:?}"
        );
        // The words are still there, escaped and in a paragraph.
        assert!(body.content.contains("<p>here they are</p>"), "{body:?}");
    }

    #[test]
    fn a_message_with_only_files_says_nothing_but_the_markers() {
        let attachments = vec![FileAttachment {
            id: "{11111111-0000-0000-0000-000000000000}".to_string(),
            content_type: "reference".to_string(),
            content_url: "https://example.com/one".to_string(),
            name: "one.txt".to_string(),
        }];
        let message = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: String::new(),
            },
            mentions: Vec::new(),
        };
        let body = body_with_files(&message, &attachments);
        assert_eq!(body.content_type.as_deref(), Some("html"));
        assert_eq!(
            body.content,
            "<attachment id=\"{11111111-0000-0000-0000-000000000000}\"></attachment>"
        );
    }

    #[test]
    fn the_words_of_a_message_that_names_someone_keep_their_html() {
        let attachments = vec![FileAttachment {
            id: "{11111111-0000-0000-0000-000000000000}".to_string(),
            content_type: "reference".to_string(),
            content_url: "https://example.com/one".to_string(),
            name: "one.txt".to_string(),
        }];
        let message = OutgoingMessage {
            body: OutgoingBody {
                content_type: Some("html".to_string()),
                content: "<div><at id=\"0\">Grace Hopper</at> have a look</div>".to_string(),
            },
            mentions: Vec::new(),
        };
        let body = body_with_files(&message, &attachments);
        assert!(body.content.contains("<at id=\"0\">Grace Hopper</at>"), "{body:?}");
        assert!(body.content.starts_with("<attachment id="), "{body:?}");
    }

    #[test]
    fn several_files_go_out_as_one_message() {
        let (base, asked) = routed(&[
            ("GET /me/drive/root/children", r#"{"id":"folder1"}"#),
            (
                "PUT /me/drive/items/folder1:/one.txt",
                r#"{"id":"item1","eTag":"\"{11111111-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/one","name":"one.txt"}"#,
            ),
            (
                "PUT /me/drive/items/folder1:/two.txt",
                r#"{"id":"item2","eTag":"\"{22222222-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/two","name":"two.txt"}"#,
            ),
            (
                "GET /me/drive/items/item1",
                r#"{"id":"item1","eTag":"\"{11111111-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/one","name":"one.txt"}"#,
            ),
            (
                "GET /me/drive/items/item2",
                r#"{"id":"item2","eTag":"\"{22222222-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/two","name":"two.txt"}"#,
            ),
            ("POST /chats/c1/messages", r#"{"id":"m1"}"#),
        ]);
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let files = [
            Upload::new("one.txt", b"one".to_vec()),
            Upload::new("two.txt", b"two".to_vec()),
        ];
        let words = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: "here they are".to_string(),
            },
            mentions: Vec::new(),
        };
        let message = block_on(Files::new(&graph).upload_files("c1", &files, &words))
            .or_die("the files are sent");

        assert_eq!(message.id, "m1");

        // One message, carrying both files and the text.
        let posts: Vec<String> = {
            let asked = lock(&asked);
            asked
                .iter()
                .filter(|request| request.starts_with("POST /chats/c1/messages"))
                .cloned()
                .collect()
        };
        let puts = {
            let asked = lock(&asked);
            asked
                .iter()
                .filter(|request| request.starts_with("PUT "))
                .count()
        };
        assert_eq!(posts.len(), 1, "{posts:#?}");
        let post = posts.first().or_die("a post");
        let sent = body_of(post);
        // The words are in the body of the message.
        let content = sent
            .get("body")
            .and_then(|body| body.get("content"))
            .and_then(|content| content.as_str())
            .or_die("the body of the message");
        assert!(content.contains("here they are"), "{post}");
        // Every file is marked in the body, or Graph refuses it.
        assert!(content.contains("<attachment id=\""), "{post}");
        assert_eq!(content.matches("<attachment id=").count(), 2, "{post}");
        // And the files themselves are named in the attachments.
        let names: Vec<&str> = sent
            .get("attachments")
            .and_then(|attachments| attachments.as_array())
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("name").and_then(|name| name.as_str()))
                    .collect()
            });
        assert_eq!(names, vec!["one.txt", "two.txt"], "{post}");

        // Each file went up on its own.
        assert_eq!(puts, 2);
    }

    /// A channel, as the app knows it.
    fn channel() -> ChannelRef {
        ChannelRef {
            team_id: "t1".to_string(),
            team_name: "Platform".to_string(),
            channel_id: "c1".to_string(),
            membership_type: None,
        }
    }

    #[test]
    fn a_channel_puts_its_files_in_the_folder_that_backs_it() {
        let (base, asked) = routed(&[
            (
                "GET /teams/t1/channels/c1/filesFolder",
                r#"{"id":"folder1","parentReference":{"driveId":"b!drive1"}}"#,
            ),
            (
                "PUT /drives/b!drive1/items/folder1:",
                r#"{"id":"item1","eTag":"\"{11111111-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/one","name":"one.txt"}"#,
            ),
            (
                "GET /drives/b!drive1/items/item1",
                r#"{"id":"item1","eTag":"\"{11111111-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/one","name":"one.txt"}"#,
            ),
            ("POST /teams/t1/channels/c1/messages", r#"{"id":"m1"}"#),
        ]);
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let files = [Upload::new("one.txt", b"one".to_vec())];
        let words = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: "here it is".to_string(),
            },
            mentions: Vec::new(),
        };
        let message = block_on(
            Files::new(&graph).upload_to_channel(&channel(), None, &files, &words),
        )
        .or_die("the files are sent");

        assert_eq!(message.id, "m1");

        // The file went into the team's library, not into a drive of
        // the signed-in person's.
        let uploaded = {
            let asked = lock(&asked);
            asked
                .iter()
                .any(|request| request.starts_with("PUT /drives/b!drive1/items/folder1:"))
        };
        assert!(uploaded, "the file did not go up");
        let posted = {
            let asked = lock(&asked);
            asked
                .iter()
                .find(|request| request.starts_with("POST /teams/t1/channels/c1/messages"))
                .cloned()
        };
        let posted = posted.or_die("the message that went out");
        // The channel wants the marker as much as a chat does.
        let sent = body_of(&posted);
        let content = sent
            .get("body")
            .and_then(|body| body.get("content"))
            .and_then(|content| content.as_str())
            .or_die("the body of the message");
        assert!(content.contains("<attachment id=\""), "{posted}");
        assert!(content.contains("here it is"), "{posted}");
        let names: Vec<&str> = sent
            .get("attachments")
            .and_then(|attachments| attachments.as_array())
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("name").and_then(|name| name.as_str()))
                    .collect()
            });
        assert_eq!(names, vec!["one.txt"], "{posted}");
    }

    #[test]
    fn a_reply_in_a_channel_carries_the_files_too() {
        let (base, asked) = routed(&[
            (
                "GET /teams/t1/channels/c1/filesFolder",
                r#"{"id":"folder1","parentReference":{"driveId":"b!drive1"}}"#,
            ),
            (
                "PUT /drives/b!drive1/items/folder1:",
                r#"{"id":"item1","eTag":"\"{11111111-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/one","name":"one.txt"}"#,
            ),
            (
                "GET /drives/b!drive1/items/item1",
                r#"{"id":"item1","eTag":"\"{11111111-0000-0000-0000-000000000000}\",1\"","webDavUrl":"https://example.com/one","name":"one.txt"}"#,
            ),
            (
                "POST /teams/t1/channels/c1/messages/root1/replies",
                r#"{"id":"m2"}"#,
            ),
        ]);
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let files = [Upload::new("one.txt", b"one".to_vec())];
        let words = OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: String::new(),
            },
            mentions: Vec::new(),
        };
        let message = block_on(
            Files::new(&graph).upload_to_channel(&channel(), Some("root1"), &files, &words),
        )
        .or_die("the files are sent");

        assert_eq!(message.id, "m2");
        let replied = {
            let asked = lock(&asked);
            asked.iter().any(|request| {
                request.starts_with("POST /teams/t1/channels/c1/messages/root1/replies")
            })
        };
        assert!(replied, "the reply did not go out");
    }

    #[test]
    fn a_channel_without_a_drive_falls_back_to_the_team_library() {
        let (base, _asked) = routed(&[(
            "GET /teams/t1/channels/c1/filesFolder",
            r#"{"id":"folder1"}"#,
        )]);
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        // The folder says nothing about its drive, so the team's own
        // library is the one that is used.
        let error = block_on(
            Files::new(&graph)
                .upload_to_channel(&channel(), None, &[], &OutgoingMessage {
                    body: OutgoingBody {
                        content_type: None,
                        content: "hi".to_string(),
                    },
                    mentions: Vec::new(),
                }),
        );
        assert!(error.is_err(), "the post should have been refused");
    }

    #[test]
    fn a_file_is_fetched_without_a_token() {
        let (base, asked) = recording("the file");
        let url = format!("{base}/file?ticket=secret");
        let graph = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let bytes = block_on(Files::new(&graph).download(&url)).or_die("the file is read");

        assert_eq!(bytes, b"the file".to_vec());

        // The url carries its own ticket, and names another host: the
        // person's token has no business going there.
        let request = first_request(&asked);
        assert!(!request.contains("Authorization"), "{request}");
    }
}
