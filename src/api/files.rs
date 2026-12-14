//! The files of a chat: what a message carries, and putting one there.
//!
//! Teams keeps the files of a chat in `OneDrive` or `SharePoint`, under a
//! folder called "Microsoft Teams Chat Files". Graph points at them.
//! The attachment of a message names the file and where it lives, and
//! a preauthenticated url is the way in.
//!
//! Putting a file in a chat is three calls rather than one. The
//! content goes up to the drive, the drive is asked what the file is
//! called and where it can be reached, and the message points at it
//! there. The message is what puts the file in the chat; the drive is
//! where it lives.

use serde::{Deserialize, Serialize};

use crate::api::chats::{Attachment, ChatMessage};
use crate::api::graph::GraphClient;
use crate::error::{Error, Result};

/// The folder the files of a chat live in.
const CHAT_FILES: &str = "Microsoft Teams Chat Files";

/// The files of a chat.
pub struct Files<'a> {
    graph: &'a GraphClient,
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
        let folder = self.folder().await?;
        let item: DriveItem = self
            .graph
            .put_bytes(&format!("/me/drive/items/{folder}:/{name}:/content"), bytes)
            .await?;
        let item = self.item(&item.id).await?;
        let message = MessageWithFile {
            body: Body {
                content_type: "html".into(),
                content: name.to_string(),
            },
            attachments: vec![FileAttachment {
                id: attachment_id(item.etag.as_deref()),
                content_type: "reference".into(),
                content_url: item.web_dav_url.clone().ok_or_else(|| {
                    Error::Config("the file has no address to be reached at".into())
                })?,
                name: item.name.clone().unwrap_or_else(|| name.to_string()),
            }],
        };
        self.graph
            .post(&format!("/chats/{chat_id}/messages"), &message)
            .await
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
    async fn item(&self, id: &str) -> Result<DriveItem> {
        let path = format!("/me/drive/items/{id}?$select=id,eTag,webDavUrl,name");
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

/// A message that carries a file.
#[derive(Debug, Serialize)]
struct MessageWithFile {
    body: Body,
    attachments: Vec<FileAttachment>,
}

/// What a message says.
#[derive(Debug, Serialize)]
struct Body {
    #[serde(rename = "contentType")]
    content_type: String,
    content: String,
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

/// The id of an attachment, which is the one the drive gives the file.
///
/// The drive names a file with a tag of the shape {GUID},1, and the
/// GUID in it is what the message points at.
fn attachment_id(etag: Option<&str>) -> String {
    let Some(etag) = etag else {
        return String::new();
    };
    etag
        .split(',')
        .next()
        .unwrap_or(etag)
        .trim_matches(|c| c == '{' || c == '}')
        .to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    use crate::testkit::{Always, OrDie, block_on, first_request, recording};

    #[test]
    fn the_id_of_an_attachment_is_the_one_in_the_tag() {
        assert_eq!(
            attachment_id(Some("{8a1b0c2d-0000-0000-0000-000000000000},1")),
            "8a1b0c2d-0000-0000-0000-000000000000"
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
