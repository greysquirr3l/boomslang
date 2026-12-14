//! The picture of a person.
//!
//! Graph keeps the picture of a person at one address, and hands it
//! back as the bytes of the image. Reading it needs a permission of
//! its own, `ProfilePhoto.Read.All`, which the sign-in asks for.

use crate::api::graph::GraphClient;
use crate::error::Result;

/// The pictures of people.
pub struct Photos<'a> {
    graph: &'a GraphClient,
}

impl<'a> Photos<'a> {
    /// Builds a picture client over a Graph client.
    pub const fn new(graph: &'a GraphClient) -> Self {
        Self { graph }
    }

    /// The picture of a person, as the bytes of the image.
    ///
    /// # Errors
    ///
    /// Returns an error when Graph refuses, which is what happens for
    /// a person who has no picture.
    pub async fn photo(&self, user_id: &str) -> Result<Vec<u8>> {
        self.graph.get_bytes(&photo_url(user_id)).await
    }
}

/// The address of a person's picture.
pub fn photo_url(user_id: &str) -> String {
    format!("/users/{user_id}/photo/$value")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_of_a_person_is_at_one_address() {
        assert_eq!(photo_url("u1"), "/users/u1/photo/$value");
    }
}
