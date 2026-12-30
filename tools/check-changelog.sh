#!/usr/bin/env bash
#
# Fails when a branch changes library code but adds nothing to CHANGELOG.md.
# See docs/rules/docs/changelog-entry.md.
#
#   tools/check-changelog.sh [base] [head]    (default: origin/main HEAD)
#
# Compares committed work with the merge base. Library code is any `src/` line
# that is not blank or a `//` comment, outside test files and fixtures. The
# script cannot tell internal-only work from a user-facing change: in CI the
# `no-changelog` label skips it.

set -euo pipefail

cd "$(dirname "$0")/.."

base="${1:-origin/main}"
head="${2:-HEAD}"

merge_base="$(git merge-base "$base" "$head")"

code="$(git diff -U0 --no-color --no-ext-diff "$merge_base" "$head" -- src \
    ':(exclude,glob)src/**/*_tests.rs' \
    ':(exclude,glob)src/**/tests.rs' \
    ':(exclude,glob)src/**/tests/**' \
    ':(exclude,glob)src/**/test_*.rs' \
    ':(exclude,glob)src/**/test_utils/**' \
    ':(exclude)src/testdata.rs' \
    ':(exclude)src/testdata' |
    awk '
        /^diff --git /  { header = 1; next }
        /^@@ /          { header = 0; next }
        header          { if (/^\+\+\+ b\//) file = substr($0, 7)
                          else if (/^--- a\//) file = substr($0, 7)
                          next }
        /^[-+][ \t]*$/  { next }
        /^[-+][ \t]*\/\// { next }
        /^[-+]/         { if (!seen[file]++) print "  " file }
    ')"

if [ -z "$code" ]; then
    echo "changelog: no library code changed"
    exit 0
fi

added="$(git diff --no-color --no-ext-diff --numstat "$merge_base" "$head" -- CHANGELOG.md | cut -f1)"
if [ "${added:-0}" -gt 0 ]; then
    echo "changelog: entry found"
    exit 0
fi

cat >&2 <<MSG
changelog: library code changed, but CHANGELOG.md has no new lines:
$code

If a downstream user would notice the change, add a bullet under
\`## [Unreleased]\` (docs/rules/docs/changelog-entry.md). If it is internal only,
say so in the PR; a maintainer adds the \`no-changelog\` label.
MSG
exit 1
