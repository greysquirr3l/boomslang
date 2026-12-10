# NOTICE — ownership of the material in this directory

Three ownership regimes live here. Know which is which before redistributing
anything.

## 1. Recovered material — proprietary, do not redistribute

`strings/` holds extracts of `strings` output from **Microsoft Teams.app**.
The app is Microsoft's proprietary product, and the literals inside it are
Microsoft's. The extracts are committed **so that citations resolve**, which
is the only reason they are here. They are not a corpus to publish.

`web/` is the same situation, one level down. It holds short excerpts cut
from the **Teams web bundle** — the JavaScript the app downloads from
`teams.live.com` at run time and serves from Microsoft's CDN. The excerpts
are a few hundred bytes each, but they are still Microsoft's code, and they
name internal service endpoints, audiences and notification vocabularies.
They are committed **so that citations resolve**, and for no other reason.

The bundle itself — 11,059 assets, 789 MB — is not committed and must not
be. It lives in the bench's run-scoped `out/` directory. `web/assets.json`
records the SHA-256 of every asset the evidence was cut from, and each one
was checked against the service worker's own manifest, so the evidence can
be re-derived from the same bytes.

Keep this repository private. If it is ever made public, drop
`strings/` and `bundle/` and keep the documents — the citations then point at
evidence that is no longer present, which is exactly the situation
[PROVENANCE.json](PROVENANCE.json) records. The extractor's command and the
SHA-256 of every dump are in that manifest, so the evidence can be rebuilt
from the same build of the app.

Derived documents in this directory — `PROTOCOL.md`, `api-docs/`,
`keys/`, `bundle/identity.json` — are marked **DO NOT SHARE — INTERNAL
WORKING DOCUMENT** for the same reason. They carry engagement detail: module
names, route surface, the permission model, internal service names. Scrub them
before any external delivery.

## 2. Public facts — fine to redistribute

Microsoft's own public documentation for the Graph APIs, the Azure AD v2
endpoints and RFC 8628. These are cited in the documents, not copied.

## 3. boomslang's own work — MIT

The client source under `src/` is boomslang's, MIT licensed. The recovered
material above is **not** covered by that licence.

## Third-party dependencies

boomslang depends on `ratatui`, `crossterm`, `cornichon`, `reqwest`,
`tokio` and others, each under its own licence. `cornichon` is MIT and is a
separate project by its own author.
