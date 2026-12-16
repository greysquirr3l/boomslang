# Security

## Reporting a vulnerability

Please do not open a public issue for a security problem, and please do
not put one in a commit message.

Report it privately instead:
<https://github.com/greysquirr3l/boomslang/security/advisories/new>

That opens an advisory only the maintainer can see. If the repository
has private vulnerability reporting turned off, ask for it to be turned
on, or reach the maintainer another way.

## What the program holds

- **The refresh token**, and the access tokens minted from it, in
  `session.json` beside the config. The file is written owner-only.
  The refresh token is the sensitive one: it can mint access tokens for
  the account. `boomslang logout` deletes it.
- **The Azure AD client secret**, if you use the call paths, in
  `config.toml` in plain text. It is wrapped so it never reaches a log
  line, but the file itself is plain text — keep it out of version
  control.
- **Message text**, in the cache file under the platform cache
  directory, also written owner-only. The `/logout` command in the
  interface deletes it; `boomslang logout` on the command line does
  not, so remove the file by hand if that matters.
- **Preferences, not secrets.** `pins.json` and the file of folded
  sidebar sections sit beside the config and hold what you pinned and
  what you folded away. Nothing private is in them.
- **The files you are attaching**, in memory, between the moment you
  pick them and the moment the message goes out. They are read from
  the disk and put up to Graph. Nothing else on the machine is read.

## What leaves your machine

The client talks to Microsoft Graph, which is the point of it.

Notifications carry a little of the message they are about: who wrote
it, and the first words of what they wrote. With `notify` on, that
goes to the desktop's notification daemon and to the terminal — and in
a remote session the terminal is on the other machine, so that is
where the preview lands.

The escape sequence is not encrypted. OSC 99 base64-encodes its
payload so that a message cannot be mistaken for the end of the
sequence; that is escaping, not hiding. Setting `notify = false` in
the config stops both.

**A file you attach is a file you upload.** It goes to the place the
conversation keeps its files, and that place is not private:

- in a chat, to your own OneDrive, in the folder Teams made called
  *Microsoft Teams Chat Files*;
- in a channel, to the team's SharePoint library, in the folder that
  backs that channel. Everybody with access to that library can see
  it, and it stays there after the message is deleted — deleting the
  message does not delete the file.

The message carries a link to the file where it lives rather than the
file's bytes, which is what Teams does too. The browser reads the
folders you open and the files you pick; it uploads nothing on its
own, and it never sends a file you did not choose.

## What the permissions reach

The application asks for nothing outside this list, and the README has
the same table with what each one unlocks.

**The person's own token.** Most of them are these, and a person can
consent to them for themselves:

| Permission | What it reaches |
| --- | --- |
| `User.Read` | who you are |
| `Chat.ReadWrite` | your chats and their messages — and hiding a chat, marking one read, and deleting your own messages |
| `Chat.Create` | starting a chat |
| `ChatMessage.Send` | sending messages, and quoting one |
| `ChannelMessage.Send` | posting in channels |
| `Team.ReadBasic.All`, `Channel.ReadBasic.All` | the teams you are in, and their channels |
| `Presence.Read.All`, `Presence.ReadWrite` | presence, and your own |
| `Files.ReadWrite` | the files in your own OneDrive — the chat's own folder is where an attached file goes |
| `Calendars.Read` | the calendar |

**The application's own token.** These need a client secret and an
administrator's consent: `Chat.Read.All` for the delta query, and
`Calls.Initiate.All` for the calls.

**The two that reach further than the rest.** Both take an
administrator's consent, and they are worth reading before they are
granted:

- `Sites.ReadWrite.All` — read and write files in the teams' SharePoint
  libraries. It is what a file in a channel needs, and it is a write
  permission over the sites an administrator can hand out. The app
  does not ask for it by default: it goes into the config's `scopes`
  when you want a channel attachment, and the sign-in asks for it
  then.
- `ChatMember.ReadWrite` — leaving a group chat. Not asked for by
  default either.

`Files.ReadWrite` *is* in the default list, because a chat attachment
cannot be sent without it. It is a permission over your own files.

## The checks

- gitleaks scans every push and pull request for committed secrets.
- The pre-push hook runs the tests, the doctests, clippy and gitleaks
  before anything leaves the machine.
- `main` is protected: a pull request needs one approving review and
  both CI checks, and a release waits for a person to approve it before
  anything is published. The rules, and the chain a release goes
  through, are in [the repository operations
  document](docs/dev/repo-operations.md).
