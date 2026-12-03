---
name: release
description: Cut an ibapi release from main, or a backport release from a release/N.x maintenance branch — version bump PR, dated changelog, annotated tag, draft GitHub release. Stops before publishing; the owner publishes the GitHub release and runs cargo publish.
argument-hint: "[X.Y.Z]"
disable-model-invocation: true
---

# Release ibapi

Releases are cut from `main`, except while `main` develops the next major: then minor and patch
releases of the current major come from its `release/N.x` branch, and after the next major
ships, that branch carries the previous major's critical fixes (see
[Maintenance releases](#maintenance-releases-releasenx) and the README's Supported Versions).
`v2-stable` / `v1-stable` are not maintained.

Every outward-facing step (merge, tag push, draft release) is **asked before it runs**. The
owner publishes the GitHub release and runs `cargo publish`; this skill never does either.

## 1. Preflight

Other agents may share the main checkout and switch its branch under you. Do all release work
in a dedicated worktree, never in the shared checkout; `$S` is your scratchpad directory.

```bash
git fetch origin --tags
WT="$S/release"
git worktree add --detach "$WT" origin/main
cd "$WT"
PREV=$(git describe --tags --abbrev=0)   # last release tag
```

- CI green on `origin/main` HEAD: `gh run list --branch main --limit 3`.
- Pick the version (or confirm `$ARGUMENTS`) from `## [Unreleased]` in `CHANGELOG.md`:
  - `Removed`, or a breaking `Changed` → major `N.0.0`. Confirm the major with the owner
    first. Its migration guide `docs/migration-N.0.md` already exists: breaking PRs added their sections during
    development. §3 step 4 releases it and, if the owner opens the next major, starts the next
    guide.
  - Any `Added`, `Changed` or `Deprecated` → minor.
  - Only `Fixed` / `Security` → patch.

## 2. Changelog audit

Every PR merged since `$PREV` has a bullet or is internal-only. Releases 5.2 (#999) and 5.3
(#1059) each shipped missing one.

List merged PRs from GitHub, not the commit log: squash subjects carry both the issue and the
PR number, and merge commits bring in every branch commit. The list also feeds attribution
in §5.

```bash
SINCE=$(git log -1 --format=%cI "$PREV")
gh pr list --base main --state merged --limit 200 --search "merged:>$SINCE" \
  --json number,title,author,closingIssuesReferences \
  --jq '.[] | "#\(.number)\t\([.closingIssuesReferences[].number | "#\(.)"] | join(","))\t@\(.author.login)\t\(.title)"' \
  > "$S/prs.tsv"
sed -n '/^## \[Unreleased\]/,/^## \[[0-9]/p' CHANGELOG.md | grep -oE '#[0-9]+' | sort -u > "$S/cited.txt"
# PRs whose own number, closing issues, or title refs appear in no bullet
awk -F'\t' 'NR==FNR { cited[$1] = 1; next }
  { refs = $1 "," $2; t = $4
    while (match(t, /#[0-9]+/)) { refs = refs "," substr(t, RSTART, RLENGTH); t = substr(t, RSTART + RLENGTH) }
    n = split(refs, r, ","); hit = 0
    for (i = 1; i <= n; i++) if (r[i] in cited) hit = 1
    if (!hit) print }' "$S/cited.txt" "$S/prs.tsv"
```

For each uncovered PR, read it (`gh pr view PR`) and either add a bullet per
[changelog entry](../../../docs/rules/docs/changelog-entry.md) or confirm it is internal
("would a downstream user notice?"). Missing bullets go into the bump PR.

## 3. Bump PR

In `$WT`: `git switch -c release-X.Y.Z`.

1. `Cargo.toml`: `version = "X.Y.Z"`.
2. `CHANGELOG.md`:
   - Rename `## [Unreleased]` to `## [X.Y.Z] - YYYY-MM-DD` (ISO 8601, today).
   - Add a fresh empty `## [Unreleased]` above it.
   - Link refs at the bottom: `[Unreleased]` → `compare/vX.Y.Z...HEAD`; add
     `[X.Y.Z]: https://github.com/wboayue/rust-ibapi/compare/vPREV...vX.Y.Z`.
3. Install snippets: replace the old `"A.B"` with `"X.Y"` wherever it appears. Find them by
   grep, not a fixed list — `grep -rn '"A\.B"' README.md docs/`. The pattern also matches the
   `version = "A.B"` table form. A patch release leaves these unchanged.
4. Major release only (`N` is the major being released): step 3 doesn't touch the
   in-development wording for `N.0`. Rewrite it:
   - `README.md` migration list: drop "(in development)" from the `vN.0` line.
   - `docs/migration-N.0.md` intro: "which is in development on `main`" and "Each breaking
     change adds its section" become released wording (the guide covers `N.0.0`); the
     milestone paragraph says the changes were tracked there.
   - `AGENTS.md` "Versioning and branches", the `main` row in `CONTRIBUTING.md`,
     `docs/rules/docs/user-docs-sync.md` and the breaking-change row in
     `.claude/skills/ship/SKILL.md`: `main` is no longer `N.0`
     development. Ask the owner what `main` is now (`N.x`, or `N+1.0` development) and write
     that; don't infer it.

   This grep covers those sites. Run it before the `N+1.0` steps below, which add lines it
   matches; expect no hits:
   ```bash
   grep -rnE 'in development|next major release|N\.0\.0-dev|N\.0 development|for N\.0\)' \
     README.md AGENTS.md CONTRIBUTING.md docs/ .claude/skills/ship/
   ```
   Hits in `precedents:` lists are history; leave them.

   If the owner opens `N+1.0` development, also:
   - Start `docs/migration-<N+1>.0.md`: sections unnumbered and grouped under `## Area`
     headings, a Contents table per area classing each section by what the compiler catches
     ([user docs sync](../../../docs/rules/docs/user-docs-sync.md)). `git add` it: step 5's
     `commit -am` skips untracked files, and check-rules-graph.sh fails when `GUIDE` names a
     missing file.
   - Add a `vN.x → v<N+1>.0` line marked "(in development)" to the README migration list, and
     point the frozen `docs/migration-N.0.md` intro forward to the new guide, as
     `docs/migration-5.0.md` does for 6.0.
   - Repoint every reference that names the live guide, including `GUIDE` in
     `tools/check-rules-graph.sh`. Find them with
     `git grep -n 'migration-N\.0' README.md AGENTS.md docs/ tools/ .claude/`. Repoint
     directives on where breaking PRs write and examples of banned citation forms (they show
     the live guide); leave `precedents:` and history. Anchor links into `migration-N.0.md`
     sections stay, since they cite the frozen guide; check 8 no longer validates them once
     `GUIDE` moves.
5. Commit, checking the branch first — `cargo publish --dry-run` below refuses a dirty tree:
   ```bash
   [ "$(git branch --show-current)" = release-X.Y.Z ] && git commit -am "Release X.Y.Z"
   ```
6. Checks. The legs mirror the `flags` matrix in `.github/workflows/ci.yml`; re-read it in case
   it changed. Rustdoc runs per leg, as in CI: intra-doc links to feature-gated paths break
   only under some legs.
   ```bash
   cargo fmt -- --check
   for flags in "" "--no-default-features --features sync" "--all-features"; do
     cargo clippy --all-targets $flags -- -D warnings || break
     RUSTDOCFLAGS="-D warnings" cargo doc --no-deps $flags || break
   done
   just test
   cargo publish --dry-run
   just rules-check   # every release; required for a major, whose step 4 edits AGENTS.md, docs/rules/ and skills
   ```
   Fixes found here are follow-up commits on the branch; re-run the checks after.
7. Push, open the PR (body via `--body-file`), wait for CI green.
8. Ask, then `gh pr merge PR --squash` — the bump is one change.

## 4. Tag

Tag the squash commit by SHA, not whatever HEAD happens to be:

```bash
git fetch origin
SHA=$(gh pr view PR --json mergeCommit -q .mergeCommit.oid)
git log -1 --oneline "$SHA"   # expect "Release X.Y.Z (#PR)" on origin/main
```

Then ask, and run `git tag -a vX.Y.Z "$SHA" -m "Release X.Y.Z" && git push origin vX.Y.Z`.

## 5. Draft GitHub release

Write the notes per [release notes](references/release-notes.md) to `$S/notes.md`, taking
authors from `$S/prs.tsv`. Then ask and run:

```bash
gh release create vX.Y.Z --draft --verify-tag --title "vX.Y.Z" --notes-file "$S/notes.md"
```

## 6. Handoff

Remove the worktree (`git worktree remove "$WT"`), then stop. Tell the owner, with the draft
URL:

1. Review and publish the draft release on GitHub.
2. `cargo publish` from a clean checkout of `vX.Y.Z`.

Optional, after they confirm: check that crates.io shows X.Y.Z and that the docs.rs build
passed. docs.rs serves an HTML "version does not exist" page until it has queued the build,
which can take a few minutes:

```bash
curl -s -A "rust-ibapi-release-check" https://crates.io/api/v1/crates/ibapi | jq -r .crate.max_version
curl -s -A "rust-ibapi-release-check" https://docs.rs/crate/ibapi/X.Y.Z/status.json   # {"doc_status":true,...}
```

## Maintenance releases (`release/N.x`)

Not `release/7.x`: that branch runs ahead of `main`, parking breaking changes for 7.0, and takes
merges from `main` rather than cherry-picks. Nothing releases from it.

Used while `main` is on the next major (for example 5.7.0 from `release/5.x` while `main` is
6.0-dev, #1192), and after that major ships for the previous major's critical-fix patches (for
example a 5.8.x from `release/5.x` while `main` is 6.x). The steps above apply, with these
differences:

- **Branch.** `release/N.x` is cut from the last N.x tag on `main` and pushed once. A new one
  needs its name added to the `pull_request` and `push` branches in
  `.github/workflows/ci.yml`, as the branch's first commit; otherwise PRs into it get no CI.
  Worktree from `origin/release/N.x`, not `origin/main`; `PREV` is the last tag on that branch.
- **Pick list.** Candidates are the commits on `main` since the branch point, minus those
  already picked. Cherry-picks get new SHAs, so match the `-x` lines, not `$PREV..main`:
  ```bash
  BASE=$(git merge-base origin/release/N.x origin/main)   # the N.x tag the branch was cut from
  git log --format=%b "$BASE..origin/release/N.x" \
    | sed -nE 's/.*cherry picked from commit ([0-9a-f]{40}).*/\1/p' > "$S/picked.txt"
  git log --format='%H %s' "$BASE..origin/main" | grep -vFf "$S/picked.txt"
  ```
  Skip the breaking ones (subject prefix `N+1.0:`), commits that depend on them, and
  `docs/rules/` / skill changes (contributor guidance lives on `main`). New variants on an
  exhaustive enum or new fields on a non-`#[non_exhaustive]` struct have shipped in minors
  (3.3.0, 4.1.0); the changelog bullet must say what breaks.
- **Bump PR.** `release-X.Y.Z` off `release/N.x`: `git cherry-pick -x` each pick, then the bump
  commit. Resolve conflicts to the N.x names, and drop the CHANGELOG hunks a pick drags in for
  commits that weren't picked. The changelog audit (§2) covers the picked PRs, not
  `gh pr list --base main`. Open the PR with `--base release/N.x`.
- **Merge.** `gh pr merge PR --rebase --match-head-commit <sha>`, not squash, so each pick
  keeps its own commit and `(cherry picked from ...)` trailer. Tag the `release/N.x` head
  after the merge (§4 assumes a squash commit on `main`).
- **Notes.** Link the changelog at the tag (`blob/vX.Y.Z/CHANGELOG.md#...`), since `main`
  doesn't have the section yet. Say in the notes which branch the release is from.
- **Sync `main` after publishing.** One PR: move the picked bullets out of `[Unreleased]`
  into a `[X.Y.Z]` section (same text as the tag), add its compare link, bump the install
  snippets. `[Unreleased]` keeps comparing from the last tag on `main`: `vX.Y.Z` isn't an
  ancestor of it.
