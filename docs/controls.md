# Controls

To see this list in the game, press `Ctrl`+`/` (`Cmd`+`/` on a Mac), or press `Esc` and choose *Keys*.
Keys marked *(new)* are not in the original game.

## Choose a keyboard layout

Under **Options → Keyboard**, choose **Original (Default)** or **Left-Handed**. Both support the compass,
arrow keys, mouse controls and custom shortcuts. The table below shows the keys that change.

| Action | Original | Left-Handed |
| --- | --- | --- |
| Move | Arrow keys | Arrow keys or W/A/S/D |
| Turn the camera | Ctrl + left/right | Ctrl + left/right or Q/E |
| Tilt the camera | Unbound | R/F |
| Zoom out/in | Shift + Z/X | Shift + Z/X or Z/X |
| Follow train, lay double track, event log, buy train | A, D, Q, R | Alt + A, D, Q, R |
| Turn station forward/back | E / Shift + E | Alt + E / Alt + Shift + E |
| Next/previous track end | X/Z | Alt + X/Z |

On a Mac use Option for Alt and for camera rotation with the arrow keys.
Click either layout once to apply all its shortcuts, even if it is already selected. This replaces custom bindings.
Choose **OK** to save or **Cancel** to restore your previous settings.
Existing editor files keep their saved layout. Older game files open with Original and retain custom assignments.

The following tables use the **Left-Handed** layout.

## Apple trackpads

Move one finger to point. Click to select or click and drag the map to pan in Look mode.
Slide two fingers horizontally to rotate and vertically to pitch. Diagonals blend the two,
with a 10° zone on either side of each axis for a straight turn or tilt. Pinch to zoom at
the pointer. A regular mouse wheel still zooms on Mac.

## Frame pacing

Click or tap the FPS readout, press Shift+F11 (Cmd+Shift+D on Mac), or launch with
`--fps` to see the graph. Use the same control to collapse it. F11 cycles the debug views.

The main number counts frames over the last second. The detail row summarizes up to ten
seconds. **1% low** is 1,000 divided by the mean duration in milliseconds of the slowest
1% of frames, rounded up to a whole frame count. **P99** is the 99th percentile interval.
**Max** and **>12 ms** show the worst interval and how many intervals exceeded 12 ms.
The three-second graph preserves the tallest spike in each column. Tall spikes clip at
the top, so check Max for their duration. 120 FPS allows 8.33 ms per frame.

**Presented** uses the physical iPad's Metal display timestamps. **Game loop** measures
time between game frames and can differ from the display's refresh rate.

## Building and looking around

| Key | Action |
| --- | --- |
| `W` / `S`, `A` / `D` | Move forward / back and left / right relative to the view. Hold `Shift` to go faster |
| `Q` / `E` | Rotate left / right |
| `R` / `F` | Tilt toward an overhead view / toward the horizon |
| `Z` / `X` | Zoom out / in |
| `N` or click the compass | Face north while keeping your position, pitch and zoom. The red tip shows your heading |
| Arrow keys, edge of the screen | Move the view (hold `Shift` to go faster); `Home`, `End`, `Page Up`, `Page Down` move it diagonally |
| Mouse wheel, `Shift`+`X` / `Shift`+`Z` | Zoom |
| Right or middle button drag, `Ctrl` + left / right | Turn the view |
| `Scroll Lock` | Centre the view |
| `Ctrl`+`F` | Toggle Free Camera without changing the pause or speed |
| `T`, `Alt`+`D` | Lay track, lay double track |
| `B`, `Alt`+`R` | Build a station, buy a train |
| `1` `2` `3` `4` | Station, track, train, signal *(new)* |
| `Alt`+`E` | Turn a free-standing station *(new)* |
| `+` / `-`, `Enter` | Raise or lower the end of the track (hold `Shift` to go faster), put it back on the ground |
| `Alt`+`X` / `Alt`+`Z` | Next / previous open end of track |
| `Delete`, `Backspace` | Remove the selected train or the track under the pointer |
| `Space` (held) | Hide trees and buildings |
| `Tab` (held) | Colour the track by owner |

Combine movement, rotation, pitch and zoom by holding several keys. Manual tilt stays fixed as you zoom.
Centring on your first station restores automatic tilt. While following a train, the train controls your position.

Click a station, city or industry to see supply, demand, production, upgrades and auctions. Click track to see who owns
it, how long and steep it is and its top speed. You can also sell your own track there.

In Free Camera, use the arrows to fly (`Shift` or `Ctrl` to go faster) and left-drag over the map to turn.
Map clicks do not select or build, but the panels still work. Choosing a building tool or jumping to a place returns to the map view.

## Trains

| Key | Action |
| --- | --- |
| `.` / `,` | Next train / next station |
| `Alt`+`A`, `C` | Follow the selected train, repaint it |
| `B`, `H` with a train selected | Bell, whistle |

## Game

| Key | Action |
| --- | --- |
| `K` / `L` in an auction | Raise the bid |
| `P`, `G` | Pause, speed 1× → 2× → 4× → ½× |
| `F1` - `F7` | Finance, competition, goals, trains, goods, industries, patents |
| `Alt`+`Q`, `Ctrl`+`G` | Log, list of cities |
| `Ctrl`+`S` / `Ctrl`+`L` | Save / load from the list |
| `F9` / `F12` | Quick save / quick load |
| `F8` | Sound |
| `Ctrl`+`O` | Options |
| `Print Screen` | Save a screenshot to `Documents/railroads-re-experimental/ScreenShots` (not on a Mac) |
| `F10` | Toggle whether track follows the land *(new)* |
| `Ctrl`+`R` | Change the game rules *(new)* |
| `Ctrl`+`B` | Write a bug report *(new)* |
| `F11` | Debug panel; a second press shows blocks, nodes and routes *(new)* |

## On a Mac

Use `Cmd` instead of `Ctrl` and `Option` instead of `Alt`. These keys are different too:

| On a Mac | Instead of | Action |
| --- | --- | --- |
| `Option` + left / right | `Ctrl` + left / right | Turn the view |
| `Cmd` + `1` … `7` | `F1` - `F7` | Reports |
| `Cmd`+`Shift`+`S` / `L` | `F9` / `F12` | Quick save / quick load |
| `Cmd`+`Shift`+`A` | `F8` | Sound |
| `Cmd`+`Shift`+`K` | `F10` | Toggle whether track follows the land |
| `Cmd`+`D` | `F11` | Debug panel |
| `Cmd`+`,` | `Ctrl`+`O` | Options |
| `Cmd`+`0` | `Scroll Lock` | Centre the view |

The function keys also work with `fn`. `Cmd`+`Q` quits and asks first if you are in a game.

## Changing keys

Open **Options → Keyboard** from the menu or press `Ctrl`+`O` (`Cmd`+`,` on a Mac) and select **Keyboard**.

1. Choose **All**, **Camera**, **Building**, **Trains** or **Game**. Scroll to the action you want.
2. Click its row, then press a key with any combination of Shift, Ctrl and Alt (Cmd and Option on a Mac).
   Press Esc to stop listening. If another action uses that shortcut, the game asks before moving it.
3. **Clear** removes one binding. **Default** restores one action. **Reset Keys** restores the selected layout
   without changing the other options.
4. Choose **OK** to save or **Cancel** to discard the edits.

Keyboard settings are saved in `Documents/railroads-re-experimental/KeyMap.xml`. Existing custom assignments take priority
over new camera defaults. If a camera key was already taken, look for **Unbound** and choose another key.
The alternate movement, rotation and zoom actions can be assigned separately. Mouse controls, platform shortcuts
and standard dialog navigation work independently of this list.
