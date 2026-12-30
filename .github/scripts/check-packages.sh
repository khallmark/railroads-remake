#!/bin/sh
# Every file in a package must be on this list, so that game data can never slip into a release, and the program must
# not hold a folder of the computer that built it.
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
# shellcheck source=packaging/edition.sh
. "$here/packaging/edition.sh"
allowed="^(README\.txt|LICENSE|THIRD-PARTY-NOTICES\.txt|$name\.exe|$name\.app/(Contents/(Info\.plist|MacOS/($name)?|Resources/(LICENSE|THIRD-PARTY-NOTICES\.txt|AppIcon\.icns|Assets\.car)?|_CodeSignature/(CodeResources)?)?)?)\$"
all=$(mktemp)
trap 'rm -f "$all"' EXIT
for archive in "$@"; do
  size=$(wc -c < "$archive" | tr -d '[:space:]')
  [ "$size" -lt 50000000 ] || { echo "$archive is too large for the program alone: $size bytes"; exit 1; }
  case "$archive" in
    *-linux.tar.gz|*-linux-arm64.tar.gz)
      # Read the members without unpacking them onto the runner.
      python3 - "$archive" "$name" > "$all" <<'PY'
import shutil
import sys
import tarfile

archive, name = sys.argv[1:]
expected = {name, "LICENSE", "THIRD-PARTY-NOTICES.txt", "README.txt"}
with tarfile.open(archive, "r:gz") as pkg:
    for member in pkg:
        filename = member.name.removeprefix("./")
        if filename not in expected or not member.isfile():
            sys.exit(f"{archive} holds an unexpected member: {member.name!r}")
        if filename == name and not member.mode & 0o100:
            sys.exit(f"{archive}: {name} is not executable")
        expected.remove(filename)
        with pkg.extractfile(member) as source:
            shutil.copyfileobj(source, sys.stdout.buffer)
if expected:
    sys.exit(f"{archive} is missing: {', '.join(sorted(expected))}")
PY
      ;;
    *.zip)
      names=$(unzip -Z1 "$archive")
      [ -n "$names" ] || { echo "$archive is empty"; exit 1; }
      extra=$(echo "$names" | sed 's#^\./##' | grep -v '^$' | grep -vE "$allowed" || true)
      [ -z "$extra" ] || { echo "$archive holds unexpected files:"; echo "$extra"; exit 1; }
      unzip -p "$archive" > "$all"
      ;;
    *) echo "$archive: unknown package format"; exit 1 ;;
  esac
  sh "$here/packaging/check-paths.sh" "$all"
  echo "$archive: fine, $size bytes"
done
