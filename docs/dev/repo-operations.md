# Repository operations

How to maintain this repository: what protects `main`, how a release is cut
and published, and where the security posture stands.

None of this belongs in the [README](../../README.md), which is for people
using the client. It lives here because it is about running the repository,
not about the terminal it runs in.

Contents:

- [Git hooks](#git-hooks)
- [Branch protection](#branch-protection)
  - [The two status checks](#the-two-status-checks)
  - [The deviation: an admin may push to `main`](#the-deviation-an-admin-may-push-to-main)
  - [The two-account review pattern](#the-two-account-review-pattern)
  - [The OSSF Scorecard posture](#the-ossf-scorecard-posture)
- [Releasing](#releasing)
  - [The chain](#the-chain)
  - [What each run state means](#what-each-run-state-means)
  - [The gate](#the-gate)
  - [The pipeline does not touch a published release](#the-pipeline-does-not-touch-a-published-release)
  - [The version bump is the only trigger](#the-version-bump-is-the-only-trigger)
  - [What the matrix builds](#what-the-matrix-builds)

## Git hooks

The checks that run before each push are listed in
[`.githooks/pre-push.conf`](../../.githooks/pre-push.conf): the tests, the
doctests, the lint profile from [`.cargo/config.toml`](../../.cargo/config.toml),
gitleaks, and the advisories. The hook program itself is installed into
`.git/hooks/`, outside the tree, and reads the config from the list above —
so the config is the tracked part and the hook follows it.

`cargo fmt` is not in the list, and it is not in CI either. The tree was
formatted with the rules of the rustfmt that was current when it was written,
and the rustfmt that ships with this toolchain wants changes across
thirty-one files. Reformatting the tree is a change of its own, and it does
not belong in the same push as the work.

## Branch protection

`main` is protected by [`.github/branch-protection.json`](../../.github/branch-protection.json),
which follows the OpenSSF Baseline branch-protection controls. Re-apply it with:

```bash
./scripts/apply-branch-protection.sh          # defaults to the current repo
./scripts/apply-branch-protection.sh owner/repo
```

There is no sync _from_ GitHub. Editing protection in the settings UI works,
but the next run of that script reverts it, so changes belong in the file.

| Setting                 | Value                        | Why                                       |
| ----------------------- | ---------------------------- | ----------------------------------------- |
| Required PR reviews     | 1                            | A reviewed change, even on a one-person repository |
| Stale reviews dismissed | yes                          | Approval does not survive new pushes      |
| Conversation resolution | required                    | Review threads get resolved, not ignored  |
| Force pushes            | blocked                     |                                           |
| Branch deletion         | blocked                     | Deleting the primary branch is deliberate |
| Status checks           | 2, strict                   | See below                                 |
| **`enforce_admins`**    | **`false`**                | **Deviation — see below**                 |

> **Applying this needs the `admin` permission, not just `push`.** A
> collaborator with push access gets a 404 from `apply-branch-protection.sh`
> rather than a 403, because the API refuses to reveal branch protection to a
> non-admin. If the script appears to do nothing, check identity with
> `gh api user --jq .login` before assuming it succeeded.

### The two status checks

They are the names CI actually _reports_, not the job ids in `ci.yml`:

```
Build, test and lint     (the `ci` workflow, job `check`)
Scan for secrets         (the `gitleaks` workflow, job `scan`)
```

Branch protection does not care which workflow reports a context — only the
name. Both of them come from separate workflows, and neither is the only
check that runs: the `ci` workflow also runs the RustSec advisories
(`rustsec/audit-check`), which reports as part of the same job.

Renaming a CI job means updating
[`.github/branch-protection.json`](../../.github/branch-protection.json) in
the same commit, or `main` becomes unmergeable on a context that will never
report.

### The deviation: an admin may push to `main`

`enforce_admins` is `false`, which is the opposite of the baseline finding:
the rules bind everybody except an administrator, who may push straight to
`main` without a pull request, a review, or the status checks.

That is a deliberate choice, not an oversight. This repository has one
maintainer. With `enforce_admins: true`, the sole admin would have to
approve their own pull request to land any work at all — GitHub does not let
a pull request's author approve it — so the repository would depend on a
second account being alive and switched at the right moment, on every single
change. A lockout is a worse failure than the bypass it allows: an admin who
can push to `main` can also change the protection rules, and a repository
whose rules cannot be changed by the person who owns it is a repository that
cannot be maintained.

The cost is honest and worth stating: the branch protection does not stop a
compromised administrator account from rewriting `main`. It stops
everyone else — a stolen contributor token, a mistake, an over-eager merge —
and it still keeps the review and the two checks on the path that contributions
actually take.

### The two-account review pattern

A pull request still needs one approving review, and the approver cannot be
its author. This repository has two GitHub accounts — `greysquirr3l` and
`sosh-ncampbell` — and the pattern is that each approves the other's.

Switch accounts with `gh auth switch --user <login>`, and switch back
afterwards: the active account is what determines who the pull request is
from and who can approve it.

    gh auth switch --user sosh-ncampbell
    gh pr review <number> --approve
    gh auth switch --user greysquirr3l

For the maintainer's own work, the direct push to `main` is the shorter
path, and it is the one the rules above explicitly leave open.

### The OSSF Scorecard posture

There is deliberately **no** `ossf/scorecard-action` workflow in
`.github/workflows/`. The baseline branch-protection controls were asked
for; the scanner that reports on them was not, and a workflow that runs
against a public repository on every push is a thing to choose rather than
inherit. Nothing is therefore *reported* by the service. The table below is
what the service would compute if the workflow were added, read by hand
against the API on 2026-12-15.

| Check | State | Notes |
| ----- | ----- | ----- |
| Branch-Protection | partial | Two required contexts, strict, one approving review, conversation resolution required, no force-push — but `enforce_admins` is off, and the Scorecard counts admin bypass as a gap |
| CI-Tests | pass | `ci.yml` runs the build, the tests, the doctests, the lint profile and the advisories on every push and every pull request |
| Code-Review | partial | Merged pull requests carry an approving review, but not from the author of the change |
| Signed-Releases | **fail** | The Scorecard looks for signature files among the release *assets* (`*.asc`, `*.sig`, …). This repository's assets are archives and a checksum file. The published `v0.1.0` _tag_ is GPG-signed; the automated tags are not — see below |
| Token-Permissions | pass | Every workflow declares a narrow `permissions:` block, read-only except where a job needs to write |
| Dependency-Update-Tool | **fail** | No `dependabot.yml`, and no version-update runs have happened |
| Security-Policy | pass | `SECURITY.md` exists and names what the client can reach |
| Pinned-Dependencies | pass | Every action is pinned to a commit SHA, with the version as a trailing comment |
| SAST | **fail** | No static analysis runs: no CodeQL, no clippy in a scored workflow |
| Fuzzing | **fail** | No fuzz targets and no fuzz job |
| Packaging | **fail** | The crate is not published to crates.io, on purpose — see `publish = false` in `Cargo.toml` |
| Maintained | partial | One maintainer, though the history is active |
| Contributors | partial | One human contributor, under two email identities |

Three of those rows are worth being honest about rather than leaving to a
badge.

**The automated tags are not signed.** `auto-tag.yml` creates an annotated
tag with `GITHUB_TOKEN`, which carries a tagger and a message and no
signature block. The `v0.1.0` tag was made by hand on the maintainer's
machine and is GPG-signed — GitHub shows it as `verified` — but every tag
the pipeline makes after it is unsigned. Signing them means giving the
release workflow a signing key, which is a credential in a GitHub secret and
therefore a decision with its own risk: a key that can sign releases is a key
that can be used to impersonate one. It is not a change to make casually.

**No fuzzing and no SAST is not the same as nothing being checked.** The lint
profile in [`.cargo/config.toml`](../../.cargo/config.toml) is a strict one —
pedantic, nursery, cargo and perf lints, with `-D warnings` — and the
advisories are scanned on every push. But a scored workflow is what the
Scorecard reads, and neither of those is one.

**The crate is not on crates.io, deliberately.** The name belongs to another
crate, and this is an application rather than a library: `cargo add boomslang`
is not a thing anybody should be able to do. `publish = false` in
`Cargo.toml` says so, and the releases carry the binaries.

## Releasing

### The chain

```
CI (green on main) → auto-tag.yml → tag → release.yml → draft → binaries → gate → published
```

The trigger is a `workflow_run`, not a push to a tag ref, and that is
deliberate: a tag created with `GITHUB_TOKEN` does **not** trigger other
workflows' `on: push` filters, so `release.yml` listens for Auto Tag's
completion instead.

The release is created as a **draft** before anything is built. A draft is on
nobody's download page, so the binaries have somewhere to go, and the thing
that publishes it is a job that waits for a human.

The notes are the changelog section for that version, taken out of the tree
at the tag rather than out of the tip of `main`: a release says what that
tag contains.

### How the tag is pushed

Auto Tag checks out with `persist-credentials: false`, so the runner has
no credential in its git config and a plain `git push` fails with "could
not read Username for 'https://github.com'". The token goes in the URL of
that one command instead:

```bash
git push \
  "https://x-access-token:${GITHUB_TOKEN}@github.com/${GITHUB_REPOSITORY}.git" \
  "refs/tags/${tag}"
```

It is used once and never written down. The alternative, turning
`persist-credentials` on, would leave a token in the git config of every
job that follows, which is the thing the flag exists to prevent.

This only ever came up when a tag was actually pushed. Every earlier run
stopped at "tag already exists", because the version in the manifest had
not moved, so the push was never reached. The failure was found by the
first release the pipeline cut by itself.

### What each run state means

Most green pushes to `main` are **not** releases, so the states below come
up often. None of the first three is a failure.

| What you see | What it means | What to do |
| --- | --- | --- |
| Auto Tag: `tag v0.1.0 already exists; nothing to do` | The version in `Cargo.toml` is `0.1.0` and `v0.1.0` is already tagged on an earlier commit. Correct — this push is not a release. | Nothing. To release, bump the version. |
| Release: `No tag points at <sha>; nothing to release` | The consequence of the above, one workflow later. Correct, and the run is green. | Nothing. |
| Release: `Resolved release tag: v0.1.0` | A tag was found and the release is starting. | Wait, then approve the gate. |
| Release: `publish` sitting in **waiting** | The draft is written and the binaries are built. This is the approval gate, and it is the only place a human is required. | **Approve and deploy** on the run page. |
| The release page shows a draft | The gate has not been passed. Nothing is published. | Approve it, or edit the release by hand. |
| Release: `v0.1.0 is already published; nothing to do` | The release for that tag is already out — a tag that was moved by hand, or a release published by hand. The pipeline stops there on purpose. | Nothing. Refresh the release by hand if it needs it. |

### The gate

The `publish` job runs in the `release` GitHub environment, which carries
required reviewers — `greysquirr3l` and `sosh-ncampbell` — so **one** of
them approving is enough. The environment also accepts deployments only from
the `main` branch or a `v*` tag, which keeps a release tied to the main
line.

An environment with no protection rules is a label, not a gate. Check it
before trusting a green run:

```bash
gh api repos/greysquirr3l/boomslang/environments/release --jq '.protection_rules'
```

Approve it from the run's page — **Approve and deploy**. Do not expect `gh`
to do it. A default `gh auth login` yields an OAuth App token (`gho_`),
which cannot review a deployment at all, on any account, including as a
repository admin:

```console
$ gh auth refresh -h github.com -s deployments
The scopes requested are invalid: deployments. (invalid_scope)
```

`gh auth refresh` can only add scopes the gh OAuth App is registered for, and
`deployments` is not one of them. The UI path is one click and it works.

### The pipeline does not touch a published release

A release that is already published is left alone. The workflow asks
whether the release for the tag is a draft, and if it is not, it stops
there, says so, and skips every job after it.

That check is there because of what a moved tag does. The pipeline
resolves the release from the commit Auto Tag tagged — but a tag moved
by hand points at a commit the pipeline never tagged, and the next run
finds it there. Without the check, that run would edit the published
release back into a draft: off the download page, with the notes a
maintainer written replaced by the changelog's.

So moving a tag is something to do with the release in hand. After the
move, the release's assets and its notes have to be brought back in
line with the tree the tag now points at, and the pipeline will leave
the release alone while they are.

### The version bump is the only trigger

Auto Tag creates `v<version>` only when that tag does not already exist, so
re-tagging cannot produce a release and re-running the release workflow
cannot either — a tag already on an earlier commit means the version has to
change.

```bash
# the one edit that starts a release
grep -n '^version' Cargo.toml
```

Then: bump → push or open a pull request → merge → CI green → Auto Tag tags →
Release runs → approve once.

The version is read out of `Cargo.toml` with `sed` rather than through
`cargo metadata`, because the workspace resolves the interface from a path
dependency that is not in the checkout when the workflow runs — see below.

### What the matrix builds

The release builds five binaries: `linux-x86_64`, `linux-aarch64`,
`macos-aarch64`, `macos-x86_64` and `windows-x86_64`, as `tar.gz`
archives and a `zip`, with a `sha256sum` file beside them.

Four things about that are worth knowing before the first release runs.

**The interface comes from a checkout beside the tree.** The client is built
on [cornichon](https://github.com/greysquirr3l/cornichon), which is a path
dependency (`../cornichon/crates/cornichon`) until a cornichon release
carries the toolkit. The checkout action refuses to write outside the
workspace, so the clone is made by hand, into the sibling directory the path
dependency looks in, at a pinned commit:

```bash
git clone --quiet https://github.com/greysquirr3l/cornichon.git ../cornichon
git -C ../cornichon checkout --quiet 04697d41c2301be8d053218bbe1e5cc53644479a
```

That commit is pinned on purpose. A moving reference would make the release
binary depend on the day it was built.

**Every step says which shell it wants.** The default shell on a Windows
runner is PowerShell, which reads `set -euo pipefail` as a variable
assignment and stops the step on its first line. The first run of the
Windows job died on the cornichon clone for exactly that reason, before it
had built anything.

**The matrix releases targets CI does not exercise.** CI runs on
`ubuntu-latest` alone, so the macOS and Windows binaries — and the
cross-compiled aarch64 one — are built for the first time in the release
workflow, on the platform that builds them. That is the trade for shipping
downloads for the platforms people actually run this on. The honest way to
close the gap is to widen the CI matrix, and that is a change to CI, not to
the release.

**The Windows binary found a bug.** The crate had never been built for
Windows before, and it did not compile: the desktop notification path was
gated as "not macOS" where it meant "Linux", and the D-Bus call it makes
does not exist there. The gate is fixed, and the terminal is the way out on
Windows, as it already was on macOS. A matrix that builds one platform
never finds that kind of thing.
