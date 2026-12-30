#!/bin/sh
# Starts the program on the screen in DISPLAY, closes it with Escape and fails if it did not end well.
set -eu

"$1" &
program=$!
window=$(timeout 60 xdotool search --sync --onlyvisible --name railroads-re | head -n 1) || true
[ -n "$window" ] || { echo "no window"; kill "$program"; exit 1; }
sleep 3
xdotool windowfocus "$window"
for _ in 1 2 3 4 5 6 7 8 9 10; do
    kill -0 "$program" 2>/dev/null || break
    xdotool key Escape
    sleep 1
done
if kill -0 "$program" 2>/dev/null; then
    echo "still running"
    kill -9 "$program"
fi
wait "$program"
echo "started and ended"
