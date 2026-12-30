#!/bin/sh
# Classic and Extended share one release. Classic starts its draft, Extended adds its packages to that draft.
# Needs TAG and GITHUB_REPOSITORY, the packages with their SHA256SUMS.txt in dist, and gh signed in.
# The text can be edited on GitHub before Extended comes: it adds its row, links and the Linux column if missing.
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
# shellcheck source=packaging/edition.sh
. "$here/packaging/edition.sh"
export GH_REPO="$GITHUB_REPOSITORY"
url="https://github.com/$GITHUB_REPOSITORY"
version=${TAG#v}
work=$(mktemp -d)
latest=$(gh release view --json tagName --jq .tagName)
drafts=$(gh release list --json tagName,isDraft --jq '.[] | select(.isDraft) | .tagName')
linux="$name-linux.tar.gz"
arm="$name-linux-arm64.tar.gz"
for archive in "$linux" "$arm"; do
  [ -f "dist/$archive" ] || { echo "Missing dist/$archive"; exit 1; }
done
set -- dist/*.zip "dist/$linux" "dist/$arm"

if [ "$name" = Railroads-RE ]; then
  [ -z "$drafts" ] || { echo "There is a draft already: $drafts"; echo "Publish or delete it, then run this job again."; exit 1; }
  sed -e "s#@URL@#$url#g; s#@TAG@#$TAG#g; s#@VERSION@#$version#g; s#@LATEST@#$latest#g; s#@LATEST_VERSION@#${latest#v}#g" \
    "$here/.github/scripts/release-notes.md" > "$work/notes.md"
  gh release create "$TAG" --draft --verify-tag --title "railroads-re $version" --notes-file "$work/notes.md" "$@" dist/SHA256SUMS.txt
  exit 0
fi

[ -n "$drafts" ] || { echo "There is no draft of Classic to add Extended $version to."; echo "Push the tag of Classic first. When its draft is there, run this job again."; exit 1; }
[ "$(echo "$drafts" | wc -l)" -eq 1 ] || { echo "There is more than one draft: $drafts"; echo "Leave only the one of Classic, then run this job again."; exit 1; }

# everything that can go wrong comes before the first change to the draft
gh release download "$drafts" --pattern SHA256SUMS.txt --dir "$work"
{ grep -v "[ *]$name-" "$work/SHA256SUMS.txt"; cat dist/SHA256SUMS.txt; } | LC_ALL=C sort -k 2 > "$work/sums"
mv "$work/sums" "$work/SHA256SUMS.txt"

before=$(gh release view "$latest" --json body --jq .body | sed -nE 's#^Source code:.*\[Extended\]\([^)]*/tree/([^)]*)\).*#\1#p')
row="| **Extended** $version, experimental | [Download]($url/releases/download/$drafts/$name-windows.zip) | [Download]($url/releases/download/$drafts/$name-macos.zip) |"
row="$row [x86]($url/releases/download/$drafts/$linux), [ARM]($url/releases/download/$drafts/$arm) |"
gh release view "$drafts" --json body --jq .body | tr -d '\r' > "$work/old.md"
# Older Classic drafts have three columns. Their short Classic row leaves the Linux cell empty.
sed -E -e '/^\| *\| *Windows *\| *macOS *\| *$/{
    s/ *$/ Linux |/
    n
    s/ *$/---|/
  }' -e '/^\| \*\*Extended\*\*/d' \
  -e '/^\| \*\*Classic\*\*/s#\[Download\](\([^)]*/Railroads-RE-linux\.tar\.gz\))#[x86](\1)#' \
  -e "/^\| \*\*Classic\*\*/a\\
$row" -e '/^Source code:/{' -e 's#, \[Extended\]\([^)]*\)##g' \
  -e "s#\[Classic\]\([^)]*/tree/[^)]*\)#&, [Extended]($url/tree/$TAG)#" \
  -e "${before:+s#\[Classic\]\([^)]*/compare/[^)]*\)#&, [Extended]($url/compare/$before...$TAG)#}" -e '}' \
  "$work/old.md" > "$work/notes.md"
grep -qF "$row" "$work/notes.md" && grep -qF "[Extended]($url/tree/$TAG)" "$work/notes.md" \
  || { echo "The text of the draft $drafts has no row or no source link of Classic, so Extended has no place in it."; exit 1; }

gh release upload "$drafts" --clobber "$@" "$work/SHA256SUMS.txt"
gh release edit "$drafts" --notes-file "$work/notes.md"
