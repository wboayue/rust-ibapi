---
name: review-issue
description: Triage a GitHub issue without implementing it — is the problem real (traced to production or probed live), does the request belong in the library (library-scope), and what is the recommended fix with alternatives. Reviews and applies labels; ends with a plan file and a drafted issue comment it posts only on the owner's go-ahead. Use when asked to review, triage or assess an issue, and by /implement-issue when no plan file exists.
argument-hint: "<issue number>"
---

# Review an issue

Issue number in, verdict out: **real?**, **in scope?**, **recommended fix**. Changes no tracked
files; writes the plan file and labels, and posts the drafted comment only on the owner's
go-ahead. The usual flow is `/review-issue $N`, the owner picks an
alternative, then [`/implement-issue`](../implement-issue/SKILL.md) `$N`, which starts from
the plan file this skill writes (and runs this skill itself only when no plan file exists).

The user invoking this skill authorizes reading, probing the paper gateway, and adding or
removing labels on the issue (step 5). It does not authorize posting a comment or closing the
issue: draft the comment and show it.

Placeholders:

- `$N` is the issue number; substitute it in the templates below, including `#$N`.
- `$S` is your scratchpad directory.
- `$WT` is your worktree root (the maintainer's is `/Users/wboayue/projects/worktrees/rust-ibapi`).
- `$P` is the main checkout's `plans/` directory: `$(git worktree list | head -1 | awk '{print $1}')/plans`;
  `mkdir -p "$P"` once.

## Parallel agents

Step 1 fans out; step 3 may, one `Plan` agent per non-trivial alternative. Send each fan-out
as one message with several `Agent` calls. Brief agents with the issue and the question, not
your hypothesis — an agent handed a conclusion returns it confirmed. Each brief names
`AGENTS.md` for conventions. Agents don't build; a probe runs in this session. Skip the
fan-out when the issue is settled in a handful of tool calls.

## 0. Intake

```bash
gh issue view $N --json title,body,labels,state,author,comments,closedByPullRequestsReferences
gh pr list --state all --search "\"#$N\""
```

Stop and report if the issue is closed, an open PR addresses it, or it is labeled `blocked`
([blocked issues](../../../docs/block-issues.md)). An existing `scope:*` label is a prior
verdict: re-check it, don't assume it.

Restate the issue in one sentence as a claim that can be checked: *what* the caller does,
*what* they observe, *what* they expected. A feature request's claim is "a caller can't do X
from the public API", or "doing X today costs Y". If the issue is too vague to state that,
the verdict is `needs-info` (step 5) — say what's missing.

If `$P/issue-$N-*.md` already exists, this is a re-review: update that file in place, and
keep its `## Decision` and `## Wire facts` unless the new evidence overturns them (say so).

Read files on `origin/main` (`git show origin/main:<path>`) or the shared checkout without
switching its branch.

## 1. Is the problem real?

Prove it per [review claims](../../../docs/rules/workflow/review-claims.md): fixtures reach
states production can't, and a reporter's reasoning about the code is a hypothesis.

| Track | Question | Evidence |
|---|---|---|
| **Production path** | Can a production constructor or wire message reach the reported state? For a feature: is X really missing, or reachable another way? | fn names, paths on `origin/main` |
| **Reference and wire facts** | What does the C# client (path in `CLAUDE.local.md`) send, accept, decode? What do `docs/wire-facts/` record? | `EClient.cs` / `EDecoder.cs` excerpts, wire-fact anchors |
| **Prior art** | Related issues and PRs (open and closed), `git log -S`, rule nodes the change would touch and their `precedents:`. Was this declined before? | `#N`, commits, node ids |
| **Version** | Reported against which release? Is it already fixed on `main`, or only on `release/5.x`? | tag, CHANGELOG entry |

If only the gateway can settle it, probe per [`/live-probe`](../live-probe/SKILL.md) §1–5,
paper only. A probe needing a tree edit runs in a throwaway worktree
(`git worktree add --detach $WT/probe-$N origin/main`), removed after. If the probe needs
market hours and it isn't, write the `- [ ]` line to `$P/live-checks.md` and give the
verdict as **unproven**, not real.

Verdict, one of:

- **Real** — reproduced, or traced to a production path. Cite it.
- **Not real** — works as documented, user error, or fixture-only. Cite what shows it.
- **Already fixed** — name the PR / release.
- **Duplicate** — name the issue.
- **Unproven** — what would settle it (a probe, a capture, reporter logs via
  `IBAPI_RAW_CAPTURE_DIR`).

A bug that's real but whose *proposed fix* is wrong is still real; step 3 handles the fix.

## 2. Does it belong in the library?

Apply [library scope](../../../docs/rules/style/library-scope.md), its conditions and "Tests
to apply", to the *request*, and again to each alternative in step 3 — the request can be out
while a thinner fix is in. The output:

- the condition that holds, by number, or why none does ("every consumer writes this" is none);
- when a caller can build it from the public API alone, the snippet — often the answer to the
  issue.

Verdict: `scope:library`, `scope:borderline` (in once thinned — say how), or
`scope:application` (say where it goes instead: companion crate, the consumer's framework,
or a doc example). A bug in existing behavior is `scope:library` unless the fix adds policy.

Which steps run depends on the verdicts:

| Verdict | Steps | Plan file | Status label (step 5) |
|---|---|---|---|
| real, in scope (`library` / `borderline`) | all | full | — |
| real, `scope:application`, no thinner fix | 0–2, 4–6 | no alternatives; where it goes instead | — |
| needs-info (step 0) or unproven on reporter input | 0–1, 4–6 | claim + what would settle it | `needs-info` |
| unproven on a capture or account setup | 0–1, 4–6 | claim + what unblocks it | see step 5, `blocked` |
| unproven on market hours | 0–1, 4–6 | claim + the `live-checks.md` line | — |
| not real, already fixed, duplicate | 0–1, 4–6 | claim + evidence | see step 5 |

## 3. Recommended fix and alternatives

Two or three alternatives. Usually one is the smallest change that fixes the issue (a doc
line, a `pub(crate)` → `pub`, a decoder fix); consider it seriously. Where an alternative is
"no library change", show the caller-side code.

For each:

- **Sketch**: public API in code (before/after), or the key internal change if internal-only.
- **Files touched** and rough size.
- **Breaking?** Decides the base: `main` (6.x, non-breaking) or `release/7.x`. A default the
  compiler can't flag stays non-breaking.
- **Screen**: [library scope](../../../docs/rules/style/library-scope.md),
  [param budget](../../../docs/rules/style/param-budget.md),
  [one-shot narrowing](../../../docs/rules/wire/one-shot-narrowing.md),
  [id parameters](../../../docs/rules/style/id-parameters.md),
  [timezone-free timestamps](../../../docs/rules/wire/timezone-free-timestamps.md) where it applies.
- **Trade-offs**: what it costs callers and maintainers.

**Recommendation** and why it beats the others. Say what would change the call (a probe
result, the owner's view on a breaking change).

## 4. Plan file

Write `$P/issue-$N-<slug>.md` ([plans and issues](../../../docs/rules/workflow/plans-and-issues.md)).
It is the hand-off to `/implement-issue`: everything that session needs goes here, not in
chat. The stamp lets it re-check only what changed since; refresh it as the last act of
step 6, after any comment this skill posts, so its own comment doesn't read as news.

```markdown
# #$N <title>

Reviewed: <YYYY-MM-DD> · origin/main <short sha> · last issue comment <createdAt, or none>

## Claim
<one sentence, step 0>

## Real? <verdict>
<evidence with paths, wire-fact anchors>

## Wire facts
<probe output + server version, in the docs/wire-facts/ shape; omit if no probe>

## Scope: <label>
<condition that holds, or why none does; caller-side snippet if one exists>

## Alternatives
### A. <name> (recommended) — <breaking?> — ~<size>
Files: <paths>
<sketch, trade-offs>
### B. ...

## Recommendation
<why; what would change it>

## Open questions
<for the owner or the reporter>

## Decision
<filled in step 6: chosen alternative, and any owner notes>
```

## 5. Labels

Review the issue's current labels against the verdicts and the repo's label set
(`gh label list --limit 100`), then apply the difference. Each label on the issue should be
one you could defend from steps 1–3; remove the ones you can't.

| Group | Labels | Rule |
|---|---|---|
| Kind | `bug`, `enhancement`, `documentation`, `refactor`, `question` | exactly one; a "bug" that works as documented changes kind to `enhancement` or `question`, with no status label |
| Scope | `scope:library`, `scope:borderline`, `scope:application` | exactly one, from step 2; skip for `invalid` / `duplicate` |
| Area | `accounts`, `orders`, `market data`, `historical`, `contracts`, `news`, `scanners`, `connection`, `subscriptions`, `decoding`, `error-handling`, `time` | the modules the fix touches, usually one or two |
| Client | `async`, `sync` | only when one client alone is affected; neither when both are |
| Cause | `tws-behavior` | the root cause is what TWS sends or does, shown by step 1 |
| Impact | `breaking-change` | only when the recommendation is breaking (base `release/7.x`) |
| Status | `needs-info`, `duplicate`, `invalid`, `blocked`, `wontfix` | unproven on reporter input → `needs-info`; duplicate → `duplicate`; user error or fixture-only → `invalid`; already fixed → none, propose closing with the PR. Blocked on a capture or account setup: blocked work lives in [`docs/block-issues.md`](../../../docs/block-issues.md), not open issues — draft its section (what unblocks it), offer it as a docs-only PR, and propose closing with `blocked`. `wontfix` and closing are the owner's call: propose, don't apply |

Leave `good first issue`, `help wanted`, `tracking`, `backport:*` and PR-only labels
(`dependencies`, `rust`) as they are; propose changes to them in the report.

```bash
gh issue edit $N --add-label "<a>,<b>" --remove-label "<c>"
```

Don't create labels. If none fits, say so in the report.

## 6. Report and draft

Show the owner, in this order:

1. **Verdicts**: real? / scope / recommendation, one line each.
2. **Labels**: added, removed, and proposed-only (`wontfix`, `good first issue`, …), each
   with its reason.
3. **Drafted issue comment** in `$S/issue-$N-comment.md`: lead with the verdict, then the
   evidence a reporter can check (paths on `main`, wire facts, probe output), then the
   recommended direction or the caller-side workaround. No internal jargon (`plans/`, rule
   ids); link `docs/rules/` nodes by URL if the reasoning matters to the reporter.
4. Open questions, and for a real in-scope issue, which alternative to implement.

Then wait. On the owner's go-ahead, post the comment:

```bash
gh issue comment $N --body-file $S/issue-$N-comment.md
```

When the owner picks an alternative, write it under `## Decision` in the plan file; if it
changes what step 5 assumed (breaking, other areas), update the labels to match. Next step:
`/implement-issue $N`.

When no PR will follow (not real, out of scope) but a probe recorded wire facts, offer a
docs-only PR adding them to `docs/wire-facts/`; they are otherwise lost with the plan file.
One docs-only PR can carry both these and a `docs/block-issues.md` section.

Last, refresh the plan's `Reviewed:` stamp.

Closing is the owner's call even when the verdict is "not real" or "duplicate".
