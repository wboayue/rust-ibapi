#!/usr/bin/env bash
#
# Validates the docs/rules/ knowledge graph, its index in AGENTS.md, and the links in
# docs/wire-facts/ and .claude/skills/.
#
#   1. every markdown link in AGENTS.md, docs/rules/**, docs/wire-facts/** and
#      .claude/skills/** resolves to a real file
#   2. every node's frontmatter `id` matches its filename stem
#   3. every `related:` id names an existing node
#   4. AGENTS.md contains no `@`-imports, and CLAUDE.md exists and contains only
#      `@AGENTS.md` (a CLAUDE.local.md turns off Claude Code's AGENTS.md fallback,
#      so CLAUDE.md imports it; any other import would inline more files into
#      context on every session, defeating the point of the index)
#   5. no node cites a `file.rs:NNN` line number — line refs rot silently the
#      same way the retired rule numbers did, and nothing recomputes them. Name
#      the fn, test, or type instead.
#   6. no node carries a `memory:` key — private memory lives outside the repo,
#      so every such reference is dead for other readers and unverifiable here.
#      Put the evidence in the node.
#   7. docs/migration-6.0.md's Contents table matches its `### N. Title`
#      sections one for one and in order: same number, same title, a link
#      equal to the heading's GitHub slug, and a class from the legend. Every
#      `(#anchor)` link in the guide resolves to a heading slug.

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

RULES_DIR="docs/rules"
WIRE_FACTS_DIR="docs/wire-facts"
SKILLS_DIR=".claude/skills"
INDEX="AGENTS.md"
ERRORS="$(mktemp)"
trap 'rm -f "$ERRORS"' EXIT

nodes() { find "$RULES_DIR" -name '*.md' ! -name 'README.md' | sort; }

# Extract a scalar field from the frontmatter block.
frontmatter_field() {
    sed -n '2,/^---$/p' "$1" | sed -n "s/^$2:[[:space:]]*//p" | head -1
}

# --- 2. id matches filename stem; collect the id set -------------------------

NODE_IDS=""
for file in $(nodes); do
    stem="$(basename "$file" .md)"
    id="$(frontmatter_field "$file" id)"

    if [ -z "$id" ]; then
        echo "$file: no 'id' in frontmatter" >>"$ERRORS"
        continue
    fi
    if [ "$id" != "$stem" ]; then
        echo "$file: id '$id' does not match filename stem '$stem'" >>"$ERRORS"
    fi
    NODE_IDS="$NODE_IDS $id"
done

# --- 3. related: ids resolve -------------------------------------------------

for file in $(nodes); do
    related="$(frontmatter_field "$file" related)"
    [ -z "$related" ] && continue

    # `related: [a, b, c]` -> one id per line
    echo "$related" | tr -d '[]' | tr ',' '\n' | while read -r ref; do
        ref="$(echo "$ref" | tr -d '[:space:]')"
        [ -z "$ref" ] && continue
        case " $NODE_IDS " in
            *" $ref "*) ;;
            *) echo "$file: related id '$ref' names no node" >>"$ERRORS" ;;
        esac
    done
done

# --- 1. markdown links resolve ----------------------------------------------

for file in $INDEX $(nodes) "$RULES_DIR/README.md" $(find "$WIRE_FACTS_DIR" "$SKILLS_DIR" -name '*.md' | sort); do
    dir="$(dirname "$file")"
    grep -o '](\([^) ]*\))' "$file" 2>/dev/null | sed 's/^](//; s/)$//' | while read -r link; do
        case "$link" in
            http://* | https://* | '#'*) continue ;;
        esac
        target="${link%%#*}"
        [ -z "$target" ] && continue
        [ -e "$dir/$target" ] || echo "$file: dead link -> $link" >>"$ERRORS"
    done
done

# --- 4. no @-imports in the index -------------------------------------------

if grep -nE '^[[:space:]]*@[A-Za-z0-9_./-]+' "$INDEX" >/dev/null 2>&1; then
    grep -nE '^[[:space:]]*@[A-Za-z0-9_./-]+' "$INDEX" |
        sed "s|^|$INDEX: @-import would inline this file into every session -> line |" >>"$ERRORS"
fi

# CLAUDE.md keeps the index loaded when a CLAUDE.local.md suppresses the AGENTS.md
# fallback; it may import the index and nothing else.
if [ ! -f CLAUDE.md ]; then
    echo "CLAUDE.md: missing; a CLAUDE.local.md would stop Claude Code loading $INDEX" >>"$ERRORS"
elif grep -vnE "^[[:space:]]*(@$INDEX)?[[:space:]]*\$" CLAUDE.md >/dev/null 2>&1; then
    grep -vnE "^[[:space:]]*(@$INDEX)?[[:space:]]*\$" CLAUDE.md |
        sed "s|^|CLAUDE.md: only '@$INDEX' allowed -> line |" >>"$ERRORS"
fi

# --- 5. no line-number citations in nodes -----------------------------------
#
# `src/foo.rs:312` is correct until the next edit to foo.rs, and nothing here can
# recompute it. Name the fn / test / type and let the reader grep.

for file in $(nodes); do
    grep -nE '[A-Za-z0-9_/.-]+\.(rs|sh|toml|md):[0-9]+' "$file" |
        sed "s|^|$file: line-number citation (name the fn or test instead) -> line |" >>"$ERRORS"
done

# --- 6. no references to private memory -------------------------------------

for file in $(nodes) "$RULES_DIR/README.md"; do
    grep -qE '^memory:' "$file" &&
        echo "$file: memory: key references files outside the repo (fold the evidence into the node)" >>"$ERRORS"
done

# --- 7. migration guide Contents table -------------------------------------

GUIDE="docs/migration-6.0.md"
if [ -f "$GUIDE" ]; then
    LC_ALL=C awk -v guide="$GUIDE" '
        function slug(h) { h = tolower(h); gsub(/[^a-z0-9_ -]/, "", h); gsub(/ /, "-", h); return h }
        /^```/ { fence = !fence; next }
        fence { next }
        /^#+ / {
            h = $0; sub(/^#+ /, "", h); s = slug(h)
            n = seen[s]++; slugs[n ? s "-" n : s] = 1
            if (match($0, /^### [0-9]+\. /)) {
                secs++; num[secs] = substr($0, 5, RLENGTH - 6); title[secs] = substr($0, RLENGTH + 1)
                anchor[secs] = s
            }
        }
        /^\| \[[0-9]+\]\(#/ {
            split($0, f, / \| /); rows++
            rnum[rows] = f[1]; sub(/^\| \[/, "", rnum[rows]); sub(/\].*/, "", rnum[rows])
            rlink[rows] = f[1]; sub(/^[^#]*#/, "", rlink[rows]); sub(/\)$/, "", rlink[rows])
            rtitle[rows] = f[2]; rclass[rows] = f[3]
        }
        {
            line = $0
            while (match(line, /\]\(#[^)]+\)/)) {
                links[++nlinks] = substr(line, RSTART + 3, RLENGTH - 4); line = substr(line, RSTART + RLENGTH)
            }
        }
        END {
            if (rows != secs) printf "%s: Contents has %d rows for %d sections\n", guide, rows, secs
            for (i = 1; i <= rows && i <= secs; i++) {
                if (rnum[i] != num[i]) { printf "%s: Contents row %d is section %s, expected %s (later rows not compared)\n", guide, i, rnum[i], num[i]; break }
                if (rtitle[i] != title[i]) printf "%s: Contents row %s title differs from its heading\n", guide, rnum[i]
                if (rlink[i] != anchor[i]) printf "%s: Contents row %s links #%s, heading slug is #%s\n", guide, rnum[i], rlink[i], anchor[i]
                if (rclass[i] !~ /^(compile|compile \+ serde|serde|runtime|mixed|none)$/) printf "%s: Contents row %s has unknown class \"%s\"\n", guide, rnum[i], rclass[i]
            }
            for (i = 1; i <= nlinks; i++) if (!(links[i] in slugs)) printf "%s: link #%s resolves to no heading\n", guide, links[i]
        }
    ' "$GUIDE" >>"$ERRORS"
fi

# --- report -----------------------------------------------------------------

count="$(wc -l <"$ERRORS" | tr -d '[:space:]')"
if [ "$count" -gt 0 ]; then
    echo "rules-graph: $count problem(s)"
    sed 's/^/  /' "$ERRORS"
    exit 1
fi

echo "rules-graph: $(nodes | wc -l | tr -d '[:space:]') nodes, all links and edges resolve"
