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
#   7. the live migration guide ($GUIDE)'s Contents matches its body: one `**[Area](#slug)**`
#      table per `## Area`, in the same order, and one row per `### Title`
#      section, in order and in its area, with the same title, a link equal to
#      the heading's GitHub slug, and a class from the legend. Every `(#anchor)`
#      link in the guide resolves to a heading slug. Sections carry no numbers
#      and nothing in the guide cites one (`### N.`, `§N`): numbers churned on
#      every concurrent merge (#1489).
#      A `###` heading before the first area is an error.
#   8. every inline or reference-style link to the live guide (`migration-7.0.md#anchor`) in
#      CHANGELOG.md, README.md, docs/** and .claude/skills/** resolves to a guide
#      heading, so a renamed heading fails until its citations follow. Those
#      files may not cite the guide by number (`migration-7.0.md §N`,
#      `migration guide §N`), and CHANGELOG's [Unreleased] holds no `§N` at all.
#      Bare `§N` elsewhere is not checked: it also cites frozen guides and
#      skill sections. Checks 7 and 8 follow $GUIDE.

set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

RULES_DIR="docs/rules"
WIRE_FACTS_DIR="docs/wire-facts"
SKILLS_DIR=".claude/skills"
INDEX="AGENTS.md"
ERRORS="$(mktemp)"
GUIDE_SLUGS="$(mktemp)"
trap 'rm -f "$ERRORS" "$GUIDE_SLUGS"' EXIT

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

GUIDE="docs/migration-7.0.md"
# A missing guide would skip checks 7 and 8; make it an error instead.
[ -f "$GUIDE" ] || echo "$GUIDE: GUIDE names a missing file; checks 7 and 8 need it" >>"$ERRORS"
if [ -f "$GUIDE" ]; then
    LC_ALL=C awk -v guide="$GUIDE" -v slugfile="$GUIDE_SLUGS" '
        function slug(h) { h = tolower(h); gsub(/[^a-z0-9_ -]/, "", h); gsub(/ /, "-", h); return h }
        {
            line = $0; gsub(/\(migration-5\.0\.md\) §[0-9]+/, "", line)
            if (line ~ /§[0-9]/) printf "%s:%d: cites a section by number; link its heading instead\n", guide, NR
        }
        /^```/ { fence = !fence; next }
        fence { next }
        /^#+ / {
            h = $0; sub(/^#+ /, "", h); s = slug(h)
            n = seen[s]++; s = n ? s "-" n : s; slugs[s] = 1; print s > slugfile
            if ($0 ~ /^## /) { incontents = (h == "Contents"); if (!incontents && h != "") { nareas++; area[nareas] = h; aslug[nareas] = s } }
            if ($0 ~ /^### [0-9]+\. /) printf "%s:%d: numbered section heading; drop the number\n", guide, NR
            else if ($0 ~ /^### / && !nareas) printf "%s:%d: section heading outside any `## Area`\n", guide, NR
            else if ($0 ~ /^### /) { secs++; title[secs] = h; anchor[secs] = s; sarea[secs] = nareas }
        }
        incontents && /^\*\*\[.*\]\(#[^)]*\)\*\*$/ {
            ncareas++; l = $0; sub(/^\*\*\[/, "", l); sub(/\)\*\*$/, "", l)
            i = index(l, "](#"); clabel[ncareas] = substr(l, 1, i - 1); clink[ncareas] = substr(l, i + 3)
        }
        incontents && /^\| \[/ {
            split($0, f, / \| /); rows++; rarea[rows] = ncareas
            l = f[1]; sub(/^\| \[/, "", l); sub(/\)$/, "", l)
            i = index(l, "](#"); rtitle[rows] = substr(l, 1, i - 1); rlink[rows] = substr(l, i + 3)
            rclass[rows] = f[2]
        }
        {
            line = $0
            while (match(line, /\]\(#[^)]+\)/)) {
                links[++nlinks] = substr(line, RSTART + 3, RLENGTH - 4); line = substr(line, RSTART + RLENGTH)
            }
        }
        END {
            if (ncareas != nareas) printf "%s: Contents has %d area tables for %d areas\n", guide, ncareas, nareas
            for (i = 1; i <= ncareas && i <= nareas; i++) {
                if (clabel[i] != area[i]) { printf "%s: Contents area %d is \"%s\", expected \"%s\" (later areas not compared)\n", guide, i, clabel[i], area[i]; break }
                if (clink[i] != aslug[i]) printf "%s: Contents area \"%s\" links #%s, heading slug is #%s\n", guide, area[i], clink[i], aslug[i]
            }
            if (rows != secs) printf "%s: Contents has %d rows for %d sections\n", guide, rows, secs
            for (i = 1; i <= rows && i <= secs; i++) {
                if (rtitle[i] != title[i]) { printf "%s: Contents row %d is \"%s\", expected section \"%s\" (later rows not compared)\n", guide, i, rtitle[i], title[i]; break }
                if (rarea[i] != sarea[i]) printf "%s: Contents row \"%s\" is under area %d, its section under %d\n", guide, title[i], rarea[i], sarea[i]
                if (rlink[i] != anchor[i]) printf "%s: Contents row \"%s\" links #%s, heading slug is #%s\n", guide, title[i], rlink[i], anchor[i]
                if (rclass[i] !~ /^(compile|compile \+ serde|serde|runtime|mixed|none)$/) printf "%s: Contents row \"%s\" has unknown class \"%s\"\n", guide, title[i], rclass[i]
            }
            for (i = 1; i <= nlinks; i++) if (!(links[i] in slugs)) printf "%s: link #%s resolves to no heading\n", guide, links[i]
        }
    ' "$GUIDE" >>"$ERRORS"
fi

# --- 8. links into the migration guide from elsewhere ------------------------

if [ -f "$GUIDE" ]; then
    GUIDE_NAME="$(basename "$GUIDE")"                       # migration-7.0.md
    NAME_RE="$(printf '%s' "${GUIDE_NAME%.md}" | sed 's/\./\\./g')"   # migration-7\.0
    VER_RE="${NAME_RE#migration-}"                          # 7\.0
    # shellcheck disable=SC2046
    for file in CHANGELOG.md README.md $(find docs .claude/skills -name '*.md' ! -path "$GUIDE"); do
        # Inline `](…guide#a)` and reference-style `]: …guide#a` link targets.
        LC_ALL=C grep -noE "(\]\(|\]: *)[^) ]*$NAME_RE\.md#[^) \"]*" "$file" | while IFS=: read -r line target; do
            anchor="${target##*#}"
            grep -qxF "$anchor" "$GUIDE_SLUGS" ||
                echo "$file:$line: link $GUIDE_NAME#$anchor resolves to no heading"
        done
        LC_ALL=C grep -nE "$NAME_RE(\.md)?\`? §[0-9]|$VER_RE migration guide §[0-9]|migration (guide )?§[0-9]" "$file" |
            sed "s|^\([0-9]*\):.*|$file:\1: cites a $GUIDE_NAME section by number; link its heading|"
    done >>"$ERRORS"
    # Released sections cite frozen guides by number; [Unreleased] cites only this one.
    LC_ALL=C awk '/^## \[Unreleased\]/ { u = 1; next } /^## \[/ { u = 0 }
        u && /§[0-9]/ { printf "CHANGELOG.md:%d: [Unreleased] cites a section by number; link its heading\n", NR }' \
        CHANGELOG.md >>"$ERRORS"
fi

# --- report -----------------------------------------------------------------

count="$(wc -l <"$ERRORS" | tr -d '[:space:]')"
if [ "$count" -gt 0 ]; then
    echo "rules-graph: $count problem(s)"
    sed 's/^/  /' "$ERRORS"
    exit 1
fi

echo "rules-graph: $(nodes | wc -l | tr -d '[:space:]') nodes, all links and edges resolve"
