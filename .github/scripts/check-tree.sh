#!/bin/sh
# Stops files that must never be in this repository: game files, programs, large files, private paths.
set -u
bad=0

files=$(git ls-files | grep -iE '\.(exe|dll|pdb|dmp|nif|kfm|kf|tga|dds|bik|webm|fpk|wav|mp3|ogg|ttf|otf|fon|zip|7z|rar|SMRailroadsSavedGame|SMRailroadsMap)$')
[ -z "$files" ] || { echo "Files that do not belong here:"; echo "$files"; bad=1; }

large=$(git ls-files -z | xargs -0 -r du -k 2>/dev/null | awk '$1 > 600 { print }')
[ -z "$large" ] || { echo "Files over 600 KB:"; echo "$large"; bad=1; }

paths=$(git grep -nIE '[A-Za-z]:[\\/]+Users[\\/]+[A-Za-z0-9]|/(Users|home)/[a-z][a-z0-9_-]+/' -- . ':!.github/scripts' ':!vendor')
[ -z "$paths" ] || { echo "Paths with a user name:"; echo "$paths"; bad=1; }

exit $bad
