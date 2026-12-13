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

## The checks

- gitleaks scans every push and pull request for committed secrets.
- The pre-push hook runs the tests, the doctests, clippy and gitleaks
  before anything leaves the machine.
