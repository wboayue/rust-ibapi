---
name: implement-issue
description: Take a reviewed GitHub issue from plan to open PR — start from /review-issue's plan file and the owner's chosen alternative, implement, run the gates, smoke test against the paper gateway, independent review, and a PR body that states the problem, the change with code, and the alternatives considered. Runs /review-issue first if no plan exists; stops for the owner's choice of approach unless one is recorded or --auto.
argument-hint: "<issue number> [--auto]"
disable-model-invocation: true
---

# Implement an issue

Issue number in, open PR out. Merging is a separate step: `/ship`, or "review and merge".

The user invoking this skill authorizes the push and `gh pr create` for this issue, and the
label edits of `/review-issue` when step 0 runs it. It does not
authorize a merge, a breaking change on `main`, or a choice of approach the owner hasn't made
and `--auto` doesn't cover (step 1).

Placeholders:

- `$N` is the issue number; substitute it in the templates below, including `#$N`.
- `$S` is your scratchpad directory.
- `$W` is the worktree, created in step 3 under `$WT`, your worktree root (the maintainer's
  is `/Users/wboayue/projects/worktrees/rust-ibapi`).
- `$P` is the main checkout's `plans/` directory: `$(git worktree list | head -1 | awk '{print $1}')/plans`;
  `mkdir -p "$P"` once. `plans/` is git-ignored and `git worktree remove` deletes ignored
  files, so plans and live checks never go in `$W/plans/`.

## Parallel agents

Fan out where the work is independent and read-only; keep writes to `$W` in this session.

| Step | Fan-out |
|---|---|
| 0 | Only when no plan file exists: `/review-issue`'s fan-outs |
| 5–7 | Gates (background Bash), smoke test, independent review, all at once |

- Send each fan-out as one message with several `Agent` calls.
- Brief agents with the target and the question, not your conclusion. Each brief names
  `AGENTS.md` for conventions.
- Only one cargo build at a time per target dir. An agent that builds uses its own
  `CARGO_TARGET_DIR` under `$S`, or doesn't build.
- Skip a fan-out when the job is a handful of tool calls (a one-line fix needs no
  three-agent verification).

## 0. Intake

Normally [`/review-issue`](../review-issue/SKILL.md) `$N` ran first and left
`$P/issue-$N-<slug>.md`. Find it and check what moved since its `Reviewed:` stamp:

```bash
ls $P/issue-$N-*.md
gh issue view $N --json state,labels,comments,closedByPullRequestsReferences
gh pr list --state open --search "\"#$N\""
git fetch origin && git log --oneline <stamp sha>..origin/main -- <chosen alternative's Files:>
git worktree list
```

Stop if the issue is closed, an open PR now addresses it, or it is labeled `blocked` or
`scope:application`. Check `ListAgents`, if available, for another session on the same issue;
message it on overlap.

No plan file: run `/review-issue $N` steps 0–5 now. If its verdict is anything but **real**,
or no alternative passes library scope, stop with its step 6 report.

Plan file present: re-check only what moved — comments created after the stamp's last
comment, and commits since the stamp on the chosen alternative's `Files:` (every alternative's
without a `## Decision`). A change that undercuts the verdict or the chosen alternative
goes back to the owner; otherwise refresh the stamp and continue.

Nothing before step 3 touches a worktree: read files on `origin/main`
(`git show origin/main:<path>`) or the shared checkout without switching its branch.

## 1. Approach

The chosen alternative is the plan's `## Decision`. Without one, show `/review-issue` step 6's
verdicts and alternatives, wait for the owner's choice, and record it under `## Decision`. With `--auto`, take the
recommendation only when it is clearly dominant and non-breaking; otherwise still stop.

A choice other than the recommendation can change the labels (`breaking-change`, area): apply
`/review-issue` step 5 to the chosen alternative.

## 2. Tests and smoke plan

Add to the plan file:

- **Tests and smoke**: what pins the fix, and what the smoke test will show a caller.

Porting a C# request or field follows [`/add-tws-feature`](../add-tws-feature/SKILL.md).

## 3. Worktree

Base: `main`, or `release/7.x` when the chosen approach is breaking (`main` is 6.x; a breaking
change needs the owner's go-ahead, which the step 1 decision gave):

```bash
git fetch origin
git worktree add $WT/issue-$N -b issue-$N-<slug> origin/<base>
```

## 4. Implement

In `$W`, on the chosen approach:

- Tests that exercise production code
  ([exercise production code](../../../docs/rules/testing/exercise-production-code.md)), and an
  integration test when the API has behavior a paper account can observe
  (`/add-tws-feature` §7).
- A doc example per new `pub fn`; a `CHANGELOG.md` entry under `## [Unreleased]` for a change
  users would notice.
- Wire facts from the plan's `## Wire facts`, moved into `docs/wire-facts/`.

Then `cargo fmt`, the `/ship` §3 self-review checklist (leftovers: temp `#[ignore]` probe
tests, `plans/` paths, `file.rs:NNN`), and commit so the reviewer sees a fixed tree. Message
`<area>: <change>`, no AI attribution; anything longer than one line goes through
`git commit -F $S/msg.txt` (`/ship` §4).

## 5–7. Gates, smoke test, review — in parallel

**Gates** (background Bash in `$W`): the full list in
[pre-PR checks](../../../docs/rules/workflow/pre-pr-checks.md), plus what the diff triggers
per [`/ship`](../ship/SKILL.md) §2. Redirect output to a file and check exit codes; a
filtered tail hides failures.

**Smoke test** (this session or one agent): [`/live-probe`](../live-probe/SKILL.md) §1–5,
paper only, client id outside 200–399. A scratchpad bin crate in `$S` with
`ibapi = { path = "$W" }` and its own target dir, calling the API as a user would and showing
the fix. Record the server version and observed result; cancel and flatten whatever it
opened. An agent reports wire facts back rather than writing them; this session adds them to
`docs/wire-facts/` with the review fixes. If the gateway is down
or the check needs market hours, add a `- [ ]` line to `$P/live-checks.md` under
`## #$N <title>`, mark smoke "pending" in the PR, and continue.

**Review**: one fresh `general-purpose` agent, never a fork. Brief it with only the branch,
base and repo path, "You are the independent reviewer: load the `review-code` skill and follow
it", and "don't run cargo in the worktree". No plan, no rationale.

Then:

- Fix critical and suggestion findings, and nitpicks that are cheap. One round only: rerun the
  gates after fixing (`just rules-check` too if wire facts or rule nodes changed), don't
  re-review. Rerun the smoke test if a fix touched the path it exercised.
- Commit everything; `git status` is clean before step 8.
- Bring back to the owner, unfixed: `[scope]` findings, and findings that question the chosen
  approach, widen scope, or need a breaking change.
- Keep the full findings list for the final report.

## 8. PR

Write `$S/pr-$N.md` from the plan and the results. Body rules are `/ship` §4; this template
adds the alternatives:

````markdown
## Problem
<what breaks, for whom; evidence: code path, wire fact, probe, or reproduction>

## Change
<one paragraph>

```rust
// before
...
// after
...
```
<before/after for each public API change; the key internal snippet if internal-only, and say so>

## Alternatives considered
| Approach | Pros | Cons |
|---|---|---|
| **<chosen>** | | |
| <alt> | | <why not> |

## Testing
- Gates: <list run>
- Smoke: <gateway, server version, observed result> | pending: <reason>
- Not covered: <...>

Closes #$N
````

```bash
git push -u origin issue-$N-<slug>
gh pr create --base <base> --title "<area>: <change>" --body-file $S/pr-$N.md
```

Rule nodes the change proves or contradicts: append the new PR number to their `precedents:`
with one line on how it ended, `just rules-check`, commit, push.

Wait for CI on the head SHA (`/ship` §5). A red leg: reproduce with that leg's flags, fix,
push.

## 9. Report

Give the owner the PR link, the CI state, the smoke result, and the review findings in full
(fixed, and left for them). Leave the worktree for the merge; `/ship` §7 cleans it up.
