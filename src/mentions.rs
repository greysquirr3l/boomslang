//! The people a message mentions.
//!
//! Graph renders an `@mention` only when the message body carries an
//! `<at>` element and a matching entry in the message's `mentions`
//! list. The compose box holds plain text, so the people it mentions
//! are remembered beside it and turned into that shape on the way out.

use crate::api::chats::{
    MentionedIdentity, MentionedUser, OutgoingBody, OutgoingMention, OutgoingMessage,
};

/// A person the compose box mentions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftMention {
    /// The Entra user id, which is how Graph names a person.
    pub user_id: String,
    /// The name the compose box shows for them.
    pub name: String,
}

impl DraftMention {
    /// The text that stands for the person in the compose box.
    #[must_use]
    pub fn marker(&self) -> String {
        format!("@{}", self.name)
    }

    /// The text the compose box holds for the person: the marker and
    /// a space after it, so the next word starts fresh.
    #[must_use]
    pub fn text(&self) -> String {
        format!("{} ", self.marker())
    }
}

/// Turn the compose box's text into a message Graph will render, with
/// the people it mentions turned into real mentions.
///
/// A message with no mention goes out as plain text, the way it
/// always has. One with mentions goes out as HTML, because that is
/// the only way Teams renders them.
#[must_use]
pub fn compose(text: &str, drafts: &[DraftMention]) -> OutgoingMessage {
    // Every mention in the text, in the order the text has them. The
    // drafts are in the order they were picked, which is not the order
    // they were written, so they are placed by where they sit.
    let mut hits: Vec<(usize, &DraftMention)> = Vec::new();
    for draft in drafts {
        let marker = draft.marker();
        let mut from = 0;
        while let Some(pos) = text.get(from..).and_then(|rest| rest.find(&marker)) {
            let at = from + pos;
            hits.push((at, draft));
            from = at + marker.len();
        }
    }
    hits.sort_by_key(|(at, _)| *at);

    // Nothing to mention: the message goes out as plain text, the way
    // it always has. A name the user edited away is only text.
    if hits.is_empty() {
        return OutgoingMessage {
            body: OutgoingBody {
                content_type: None,
                content: text.to_string(),
            },
            mentions: Vec::new(),
        };
    }

    let mut html = String::new();
    let mut mentions: Vec<OutgoingMention> = Vec::new();
    let mut cursor = 0;
    for (at, draft) in hits {
        // A name picked twice is two mentions, but they sit at the same
        // place: the second one starts inside the first and is left
        // alone.
        if at < cursor {
            continue;
        }
        html.push_str(&escape(text.get(cursor..at).unwrap_or_default()));
        let id = i64::try_from(mentions.len()).unwrap_or(0);
        html.push_str("<at id=\"");
        html.push_str(&id.to_string());
        html.push_str("\">");
        html.push_str(&escape(&draft.name));
        html.push_str("</at>");
        mentions.push(OutgoingMention {
            id,
            mention_text: draft.name.clone(),
            mentioned: MentionedIdentity {
                user: MentionedUser {
                    id: draft.user_id.clone(),
                    display_name: draft.name.clone(),
                },
            },
        });
        cursor = at + draft.marker().len();
    }
    html.push_str(&escape(text.get(cursor..).unwrap_or_default()));

    OutgoingMessage {
        body: OutgoingBody {
            content_type: Some("html".to_string()),
            content: format!("<div>{html}</div>"),
        },
        mentions,
    }
}

/// Escape the text for the HTML body Graph wants.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' => out.push_str("<br>"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(id: &str, name: &str) -> DraftMention {
        DraftMention {
            user_id: id.to_string(),
            name: name.to_string(),
        }
    }

    #[test]
    fn a_message_with_nobody_mentioned_stays_plain_text() {
        let message = compose("hello", &[]);
        assert_eq!(message.body.content_type, None);
        assert_eq!(message.body.content, "hello");
        assert_eq!(message.mentions, Vec::new());
    }

    #[test]
    fn a_mention_becomes_an_at_element() {
        let message = compose("@Ada hello", &[draft("u1", "Ada")]);
        assert_eq!(message.body.content_type.as_deref(), Some("html"));
        assert_eq!(
            message.body.content,
            "<div><at id=\"0\">Ada</at> hello</div>"
        );
        assert_eq!(message.mentions.len(), 1);
        assert_eq!(message.mentions.first().map(|m| m.id), Some(0));
        assert_eq!(
            message.mentions.first().map(|m| m.mention_text.as_str()),
            Some("Ada")
        );
        assert_eq!(
            message
                .mentions
                .first()
                .map(|m| m.mentioned.user.id.as_str()),
            Some("u1")
        );
    }

    #[test]
    fn the_mentions_are_numbered_in_the_order_the_text_has_them() {
        let message = compose(
            "@Bryel @Ada hello",
            &[draft("u1", "Ada"), draft("u2", "Bryel")],
        );
        assert_eq!(
            message.body.content,
            "<div><at id=\"0\">Bryel</at> <at id=\"1\">Ada</at> hello</div>"
        );
        assert_eq!(
            message.mentions.first().map(|m| m.mention_text.as_str()),
            Some("Bryel")
        );
        assert_eq!(
            message.mentions.get(1).map(|m| m.mention_text.as_str()),
            Some("Ada")
        );
    }

    #[test]
    fn the_text_around_a_mention_is_escaped() {
        let message = compose("a < b & c @Ada d > e", &[draft("u1", "Ada")]);
        assert_eq!(
            message.body.content,
            "<div>a &lt; b &amp; c <at id=\"0\">Ada</at> d &gt; e</div>"
        );
    }

    #[test]
    fn a_name_picked_twice_is_two_mentions() {
        let message = compose("@Ada and @Ada", &[draft("u1", "Ada"), draft("u1", "Ada")]);
        assert_eq!(
            message.body.content,
            "<div><at id=\"0\">Ada</at> and <at id=\"1\">Ada</at></div>"
        );
        assert_eq!(message.mentions.len(), 2);
    }

    #[test]
    fn a_name_that_was_edited_away_is_no_longer_a_mention() {
        let message = compose("@Ad hello", &[draft("u1", "Ada")]);
        assert_eq!(message.body.content_type, None);
        assert_eq!(message.body.content, "@Ad hello");
        assert_eq!(message.mentions, Vec::new());
    }

    #[test]
    fn a_line_break_becomes_a_break_tag() {
        let message = compose("one\ntwo", &[]);
        assert_eq!(message.body.content, "one\ntwo");
        let message = compose("one\n@Ada two", &[draft("u1", "Ada")]);
        assert_eq!(
            message.body.content,
            "<div>one<br><at id=\"0\">Ada</at> two</div>"
        );
    }
}
