//! A demo workspace, for `boomslang demo` and the screenshots.
//!
//! Everyone and everything here is made up. Nothing is fetched and no
//! account is involved: the demo exists so the interface can be tried,
//! recorded and tested without signing in.

use std::time::Instant;

use jiff::{SignedDuration, Timestamp};

use crate::api::channels::{Channel, Team};
use crate::api::chats::{
    Attachment, Chat, ChatMember, ChatMessage, IdentitySet, Mention, MessageBody, MessagePage,
    Reaction, User, Viewpoint,
};
use crate::cache::MessageCache;
use crate::tui::app::{App, Focus};

/// The demo's own user id.
pub const ME: &str = "u-me";

fn user(id: &str, name: &str) -> IdentitySet {
    IdentitySet {
        user: Some(User {
            id: Some(id.into()),
            display_name: Some(name.into()),
            principal_name: None,
        }),
    }
}

fn member(id: &str, name: &str) -> ChatMember {
    ChatMember {
        id: Some(format!("m-{id}")),
        user_id: Some(id.into()),
        display_name: Some(name.into()),
        email: None,
        tenant_id: None,
    }
}

fn message(id: &str, (uid, name): (&str, &str), at: Timestamp, html: &str) -> ChatMessage {
    ChatMessage {
        id: id.into(),
        created_at: Some(at),
        kind: Some("message".into()),
        from: Some(user(uid, name)),
        body: Some(MessageBody {
            content: Some(html.into()),
            content_type: Some("html".into()),
        }),
        ..ChatMessage::default()
    }
}

const ADA: (&str, &str) = ("u-ada", "Ada Lovelace");
const GRACE: (&str, &str) = ("u-grace", "Grace Hopper");
const LINUS: (&str, &str) = ("u-linus", "Linus Okafor");
const SAM: (&str, &str) = (ME, "Sam Rivera");

/// The Platform Guild conversation, oldest first: one of every kind of
/// message the client draws.
#[allow(clippy::too_many_lines)]
fn conversation(now: Timestamp) -> Vec<ChatMessage> {
    let ago = |minutes: i64| now - SignedDuration::from_secs(minutes * 60);
    let (ada, grace, linus, me) = (ADA, GRACE, LINUS, SAM);

    let mut react = message(
        "m5",
        grace,
        ago(31),
        "<p>Shipped it 🚀 the canary is green across all three regions</p>",
    );
    react.reactions = vec![
        Reaction {
            reaction_type: Some("like".into()),
            user: Some(user("u-ada", "Ada Lovelace")),
        },
        Reaction {
            reaction_type: Some("like".into()),
            user: Some(user(ME, "Sam Rivera")),
        },
        Reaction {
            reaction_type: Some("heart".into()),
            user: Some(user("u-linus", "Linus Okafor")),
        },
    ];
    let mut reply = message(
        "m7",
        linus,
        ago(12),
        r#"<p>Agreed. <at id="0">Sam Rivera</at> can you take the rollback plan? Notes are in <a href="https://example.com/runbook">the runbook</a>.</p>"#,
    );
    reply.mentions = vec![Mention {
        id: Some(0),
        mention_text: Some("Sam Rivera".into()),
        mentioned: Some(user(ME, "Sam Rivera")),
    }];
    reply.attachments = vec![
        Attachment {
            content_type: Some("messageReference".into()),
            content: Some(
                r#"{"messagePreview":"Do we have a rollback path if the migration stalls?","messageSender":{"user":{"displayName":"Ada Lovelace"}}}"#
                    .into(),
            ),
            ..Attachment::default()
        },
        // A file, with the link to where Teams keeps it.
        Attachment {
            content_type: Some("reference".into()),
            name: Some("rollback-plan.md".into()),
            content_url: Some("https://example.com/rollback-plan.md".into()),
            ..Attachment::default()
        },
    ];
    let mut urgent = message(
        "m9",
        ada,
        ago(3),
        "<p>Heads up: the <b>cert on the edge proxy</b> expires <i>tonight</i>.</p>",
    );
    urgent.importance = Some("urgent".into());
    let mut call = ChatMessage {
        id: "m6".into(),
        created_at: Some(ago(25)),
        kind: Some("systemEventMessage".into()),
        ..ChatMessage::default()
    };
    call.event_detail = Some(serde_json::json!({
        "@odata.type": "#microsoft.graph.callEndedEventMessageDetail",
        "callDuration": "PT23M4S"
    }));

    vec![
        message(
            "m1",
            ada,
            now - SignedDuration::from_secs(26 * 3600),
            "<p>Morning all — migration dry run starts at ten.</p>",
        ),
        message(
            "m2",
            grace,
            ago(48),
            "<p>Dry run finished. Two warnings, both cosmetic.</p>",
        ),
        message(
            "m3",
            me,
            ago(46),
            "<p>Nice. I'll fold the fixes into the release branch :)</p>",
        ),
        message(
            "m4",
            me,
            ago(45),
            "<pre><code>git switch release/2.4\ncargo test --workspace</code></pre>",
        ),
        react,
        call,
        message(
            "m8",
            me,
            ago(8),
            "<p>On it — will post the plan here within the hour.</p>",
        ),
        reply,
        urgent,
    ]
}

/// The chat list, newest first, with `last` as the Platform Guild's
/// latest message.
#[allow(clippy::too_many_lines)]
fn chat_list(now: Timestamp, last: Option<ChatMessage>) -> Vec<Chat> {
    let ago = |minutes: i64| now - SignedDuration::from_secs(minutes * 60);
    let (ada, grace, linus, me) = (ADA, GRACE, LINUS, SAM);

    let platform = Chat {
        id: "c-platform".into(),
        topic: Some("Platform Guild".into()),
        conversation_type: Some("group".into()),
        members: vec![
            member("u-ada", ada.1),
            member("u-grace", grace.1),
            member("u-linus", linus.1),
            member(ME, me.1),
        ],
        last_message: last,
        last_updated: Some(ago(3)),
        viewpoint: Some(Viewpoint {
            last_read: Some(ago(20)),
            is_hidden: false,
        }),
        tenant_id: None,
        channel: None,
    };
    let one = |id: &str, (uid, name): (&str, &str), minutes: i64, text: &str, read: i64| Chat {
        id: id.into(),
        topic: None,
        conversation_type: Some("oneOnOne".into()),
        members: vec![member(uid, name), member(ME, me.1)],
        last_message: Some(message(
            &format!("{id}-last"),
            (uid, name),
            ago(minutes),
            text,
        )),
        last_updated: Some(ago(minutes)),
        viewpoint: Some(Viewpoint {
            last_read: Some(ago(read)),
            is_hidden: false,
        }),
        tenant_id: None,
        channel: None,
    };
    let group =
        |id: &str, topic: &str, kind: &str, minutes: i64, from: (&str, &str), text: &str| Chat {
            id: id.into(),
            topic: Some(topic.into()),
            conversation_type: Some(kind.into()),
            members: vec![member(from.0, from.1), member(ME, me.1)],
            last_message: Some(message(&format!("{id}-last"), from, ago(minutes), text)),
            last_updated: Some(ago(minutes)),
            viewpoint: Some(Viewpoint {
                last_read: Some(ago(minutes - 1)),
                is_hidden: false,
            }),
            tenant_id: None,
            channel: None,
        };

    vec![
        platform,
        one(
            "c-ada",
            ada,
            6,
            "<p>can you review my PR before lunch?</p>",
            30,
        ),
        group(
            "c-design",
            "Design Crit",
            "group",
            40,
            grace,
            "<p>new mocks are up in figma</p>",
        ),
        one("c-linus", linus, 95, "<p>thanks, that fixed it 🙏</p>", 0),
        group(
            "c-standup",
            "Daily Standup",
            "meeting",
            180,
            linus,
            "<p>notes posted</p>",
        ),
        group(
            "c-oncall",
            "On-call Rotation",
            "group",
            600,
            ada,
            "<p>swap with me next week?</p>",
        ),
        one("c-grace", grace, 1500, "<p>see you at the offsite</p>", 0),
        group(
            "c-coffee",
            "Coffee ☕",
            "group",
            3000,
            grace,
            "<p>the new grinder is in</p>",
        ),
        group(
            "c-infra",
            "Infra Budget Q3",
            "meeting",
            9000,
            linus,
            "<p>approved</p>",
        ),
    ]
}

/// The demo team's channels, General first.
fn channels() -> Vec<Chat> {
    let team = Team {
        id: "t-platform".into(),
        display_name: Some("Platform Engineering".into()),
        ..Team::default()
    };
    [
        ("ch-general", "General", "standard"),
        ("ch-releases", "Releases", "standard"),
        ("ch-incidents", "Incidents", "private"),
    ]
    .iter()
    .map(|(id, name, kind)| {
        Chat::from_channel(
            &team,
            &Channel {
                id: (*id).into(),
                display_name: Some((*name).into()),
                membership_type: Some((*kind).into()),
                ..Channel::default()
            },
        )
    })
    .collect()
}

/// The General channel's threads, newest post first, as Graph sends a
/// page.
fn general(now: Timestamp) -> Vec<ChatMessage> {
    let ago = |minutes: i64| now - SignedDuration::from_secs(minutes * 60);
    let reply = |id: &str, who: (&str, &str), minutes: i64, html: &str, root: &str| {
        let mut m = message(id, who, ago(minutes), html);
        m.reply_to_id = Some(root.into());
        m
    };
    let mut launch = message(
        "g1",
        GRACE,
        ago(300),
        "<p>2.4 is out to the canary ring. Shout here if anything looks off.</p>",
    );
    launch.subject = Some("Release 2.4".into());
    launch.replies = vec![
        reply(
            "g1-1",
            ADA,
            280,
            "<p>Dashboards look clean from here.</p>",
            "g1",
        ),
        reply(
            "g1-2",
            LINUS,
            250,
            "<p>p99 latency is down 12% 🎉</p>",
            "g1",
        ),
        reply(
            "g1-3",
            SAM,
            230,
            "<p>Promoting to the next ring after lunch.</p>",
            "g1",
        ),
        reply(
            "g1-4",
            GRACE,
            60,
            "<p>All rings green. Closing this out.</p>",
            "g1",
        ),
    ];
    let mut offsite = message(
        "g2",
        LINUS,
        ago(90),
        "<p>Who's in for the offsite on the 18th? Reply here so I can book the room.</p>",
    );
    offsite.subject = Some("Offsite".into());
    offsite.replies = vec![
        reply("g2-1", ADA, 85, "<p>In!</p>", "g2"),
        reply("g2-2", GRACE, 70, "<p>Count me in.</p>", "g2"),
    ];
    let question = message(
        "g3",
        ADA,
        ago(15),
        "<p>Is anyone else seeing slow CI on the monorepo today?</p>",
    );
    vec![question, offsite, launch]
}

/// A made-up workspace: four people, nine chats, a team with three
/// channels, and a conversation that shows off every kind of message the
/// client draws.
pub fn workspace() -> App {
    let now = Timestamp::now();
    let messages = conversation(now);
    let chats = chat_list(now, messages.last().cloned());

    let mut cache = MessageCache::new();
    cache.set_user(ME);
    cache.set_chats(Vec::new());
    let mut newest_first = messages;
    newest_first.reverse();
    cache.merge_latest(
        "c-platform",
        MessagePage {
            messages: newest_first,
            older: Some("more".into()),
        },
    );
    cache.merge_latest(
        "ch-general",
        MessagePage {
            messages: general(now),
            older: None,
        },
    );
    let mut app = App::new(cache);
    app.me = Some(ME.into());
    app.me_name = Some(SAM.1.into());
    app.live = true;
    app.set_chats(chats);
    app.set_channel_list(channels());
    app.selected = 0;
    app.focus = Focus::Messages;
    app.last_sync = Some(Instant::now());
    app.divider = Some((
        "c-platform".into(),
        now - SignedDuration::from_secs(20 * 60),
    ));
    app.status = "9 chats".into();
    for (id, status) in [
        ("u-ada", "Available"),
        ("u-grace", "Busy"),
        ("u-linus", "Away"),
        (ME, "Available"),
    ] {
        app.presence.insert(id.into(), status.into());
    }
    app
}

/// Lines the demo's people say, in turn.
const SCRIPT: &[(&str, &str, &str)] = &[
    (
        "c-ada",
        "u-ada",
        "<p>PR is up — <b>small</b> one, promise 🙏</p>",
    ),
    (
        "c-platform",
        "u-grace",
        "<p>Cert renewed. Expiry is now <i>next</i> December 🎉</p>",
    ),
    (
        "c-design",
        "u-grace",
        "<p>Dark mode mocks are in. Opinions welcome!</p>",
    ),
    (
        "c-linus",
        "u-linus",
        "<p>Lunch? The ramen place has a new menu 🍜</p>",
    ),
    (
        "c-platform",
        "u-ada",
        r#"<p>Runbook updated: <a href="https://example.com/runbook">example.com/runbook</a></p>"#,
    ),
    (
        "c-oncall",
        "u-ada",
        "<p>Pager was quiet overnight. Handing over clean.</p>",
    ),
];

/// The display name of a demo person.
fn name_of(id: &str) -> &'static str {
    match id {
        "u-ada" => "Ada Lovelace",
        "u-grace" => "Grace Hopper",
        "u-linus" => "Linus Okafor",
        _ => "Sam Rivera",
    }
}

/// Someone says something. Returns the updated chat list, the chat it
/// landed in and the page that chat now starts with, newest first.
pub fn incoming(app: &App, step: usize) -> Option<(Vec<Chat>, String, MessagePage)> {
    let (chat_id, author, html) = SCRIPT.get(step % SCRIPT.len())?;
    let now = Timestamp::now();
    let new = message(
        &format!("demo-{step}"),
        (author, name_of(author)),
        now,
        html,
    );
    let mut chats = app.chats().to_vec();
    let chat = chats.iter_mut().find(|c| c.id == *chat_id)?;
    chat.last_message = Some(new.clone());
    chat.last_updated = Some(now);

    let mut page: Vec<ChatMessage> = app.cache.history(chat_id).map_or_else(Vec::new, |h| {
        h.messages.iter().rev().take(20).cloned().collect()
    });
    page.insert(0, new);
    Some((
        chats,
        (*chat_id).to_string(),
        MessagePage {
            messages: page,
            older: None,
        },
    ))
}

/// The message Graph would hand back for something you sent.
/// A message of yours that carries files, in the demo.
///
/// There is no drive to put files in here, so the message names them
/// instead.
pub fn sent_with_files(text: &str, step: u64, names: &[String]) -> ChatMessage {
    let mut message = sent(text, step);
    message.attachments = names
        .iter()
        .map(|name| Attachment {
            content_type: Some("reference".into()),
            name: Some(name.clone()),
            ..Default::default()
        })
        .collect();
    message
}

pub fn sent(text: &str, step: u64) -> ChatMessage {
    let mut html = String::new();
    for line in text.split('\n') {
        html.push_str("<p>");
        html.push_str(&line.replace('&', "&amp;").replace('<', "&lt;"));
        html.push_str("</p>");
    }
    message(
        &format!("sent-{step}"),
        (ME, name_of(ME)),
        Timestamp::now(),
        &html,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspace_has_a_conversation_to_show() {
        let app = workspace();
        assert_eq!(app.chats().iter().filter(|c| !c.is_channel()).count(), 9);
        assert_eq!(app.chats().iter().filter(|c| c.is_channel()).count(), 3);
        assert!(app.selected_history().is_some_and(|h| h.messages.len() > 5));
        assert_eq!(app.unread_chats(), 1);
    }

    #[test]
    fn the_general_channel_has_threads_in_posting_order() {
        let app = workspace();
        let roots: Vec<&str> = app.cache.history("ch-general").map_or_else(Vec::new, |h| {
            h.messages.iter().map(|m| m.id.as_str()).collect()
        });
        assert_eq!(roots, ["g1", "g2", "g3"]);
    }

    #[test]
    fn channels_follow_the_chats_under_their_team() {
        let app = workspace();
        let visible = app.visible_chats();
        let sections: Vec<String> = visible
            .iter()
            .filter_map(|i| app.chats().get(*i).map(|c| app.section(c)))
            .collect();
        assert_eq!(sections.first().map(String::as_str), Some("Chats"));
        assert_eq!(
            sections.last().map(String::as_str),
            Some("Platform Engineering")
        );
        // A chat poll keeps the channels.
        let mut app = app;
        let chats: Vec<_> = app
            .chats()
            .iter()
            .filter(|c| !c.is_channel())
            .cloned()
            .collect();
        app.set_chat_list(chats);
        assert_eq!(app.chats().iter().filter(|c| c.is_channel()).count(), 3);
    }

    #[test]
    fn incoming_messages_join_the_conversation() {
        let mut app = workspace();
        for step in 0..SCRIPT.len() {
            let next = incoming(&app, step);
            assert!(next.is_some(), "no scripted line at step {step}");
            let Some((chats, chat_id, page)) = next else {
                return;
            };
            app.set_chats(chats);
            assert!(app.cache.merge_latest(&chat_id, page));
        }
        assert!(app.unread_chats() >= 3);
    }

    #[test]
    fn a_sent_message_is_yours() {
        let message = sent("hi <there>", 1);
        assert_eq!(message.author_id(), Some(ME));
        assert_eq!(message.text(), "hi <there>");
    }
}
