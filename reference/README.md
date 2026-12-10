# reference/ — what was recovered, and how to check it

This directory is the recovered material boomslang is built against. It is a
**consuming corpus**: the material lives here, next to the code that depends on
it, rather than in the reverse-engineering bench that produced it.

## Layout

| Path | What it is |
|---|---|
| [PROTOCOL.md](PROTOCOL.md) | The protocol map: auth, services, ECS, and the honest limits |
| [web/WEB-PROTOCOL.md](web/WEB-PROTOCOL.md) | The protocol map for the **web bundle** the native app downloads: chatsvc, the realtime channels, and incoming calls |
| [web/routes.json](web/routes.json) | That surface, machine-readable, with evidence labels |
| [web/evidence.txt](web/evidence.txt) | The evidence for it: one line per claim, each naming its asset and byte offset |
| [web/spec.tsv](web/spec.tsv) | How the evidence is cut: the claims and the literal each is found by |
| [web/assets.json](web/assets.json) | The assets the evidence came from, hashed and checked against the service worker's manifest |
| [api-docs/API.md](api-docs/API.md) | The HTTP surface boomslang actually calls, rendered |
| [api-docs/routes.json](api-docs/routes.json) | The same surface, machine-readable, with evidence labels |
| [keys/identities.json](keys/identities.json) | Client ids, redirect URIs, authorities, ECS hosts |
| [bundle/identity.json](bundle/identity.json) | Which build was analysed, by name and SHA-256 |
| [bundle/Info.plist](bundle/Info.plist) | The bundle's own plist |
| [strings/](strings/) | The evidence for PROTOCOL.md: line-stable extracts of the `strings` dumps |
| [PROVENANCE.json](PROVENANCE.json) | What produced each artefact, and the hashes to check it |
| [NOTICE.md](NOTICE.md) | Ownership regimes |

## Checking a claim

Every claim in `PROTOCOL.md` and `web/WEB-PROTOCOL.md` cites `path:line`.
The extracts under `strings/` have the **same line numbers** as the full
`strings` dumps they were cut from, so the citation means the same thing in
either. The lines in `web/evidence.txt` are numbered by the spec, so they
mean the same thing too.

```bash
python3 ../../Other/reverse/tools/verify_citations.py reference/PROTOCOL.md --root reference
python3 ../../Other/reverse/tools/verify_citations.py reference/web/WEB-PROTOCOL.md --root reference --snippets
python3 ../../Other/reverse/tools/provenance.py verify --manifest reference/PROVENANCE.json
```

To regenerate the dumps and the extracts from the app bundle:

```bash
strings -a -n 6 "…/Contents/MacOS/MSTeams" > MSTeams.txt
python3 ../../Other/reverse/tools/extract_evidence.py MSTeams.txt --output strings/MSTeams.txt --json
```

To regenerate the web evidence:

```bash
python3 ../../Other/reverse/tools/extract_web_evidence.py \
  --assets out/teams-web/assets \
  --spec reference/web/spec.tsv \
  --output reference/web/evidence.txt --json
```

`PROVENANCE.json` carries the SHA-256 of each dump and each bundle asset, so
a regenerated file can be compared against the one the documents were written
from.

## Evidence labels

| Label | Means |
|---|---|
| `string xref` | A literal in the analysed binary, at the cited line |
| `web bundle xref` | A literal in the downloaded web bundle, at the cited evidence line |
| `inference` | Read off two or more literals; the composition is not itself a literal |
| `public documentation` | Microsoft Learn documents it |
| `public third-party research` | A third party documents it; not verified here |

## What is *not* here

The Teams **media plane**: ICE, DTLS, SRTP, Opus. The native app carries it in
`libskypert.dylib` and the web bundle in the Skype calling stack, but there
is no Rust equivalent of the Teams media platform, and boomslang does not
reimplement one.

Also not here: the **wire bodies** of the chatsvc long-poll and push
responses. The client parses them into a schema that *is* in the bundle, but
the server-defined JSON is not — it would need a live capture.

And nothing in `web/` is **implemented** yet. boomslang's chat and presence
still go through documented Graph APIs; see §7 of
[web/WEB-PROTOCOL.md](web/WEB-PROTOCOL.md).
