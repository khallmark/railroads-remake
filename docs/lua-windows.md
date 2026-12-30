# Lua windows for Extended

This is an experimental API on the rules editor branch. It builds on the [gameplay prototype](lua-prototype.md). Only enable code from authors you trust. Use copies of saved games, especially for Right Now.

## Try the two examples

With the original game data installed, run from the repository root.

```sh
cargo build --locked -p smr-game --bin smr-game
export SMR_MODS_DIR="$PWD/mods"
target/debug/smr-game --user-dir "$(mktemp -d)"
```

1. In **Mods & Maps**, enable **[Lua] Game Rules**. Open **Customize** in scenario setup or **Ctrl+R** in a running game. The game menu works too.
2. Try **Boom**. The tabs count what it changes and the footer says what it is for. Drag a freight slider or move it with the arrow keys, then use that row's **Reset**. Filter locomotives and clear the matches for one side. **Save As** writes the familiar JSON preset. Cancel discards draft rules and difficulty changes. Saving and deleting a preset are immediate.
3. During play, try **Right Now**. Add cash or advance a year, then cancel. Those actions persist. A time skip simulates the intervening turns and skips auction participation and news. Historical Industry Progression still gets its annual events.
4. Save and disable the interface. Open that save again and inspect the settings in the native editor. A UI-only mod creates no save dependency. Gameplay mods still follow their [own save rules](modding.md#saves-and-limits).
5. Enable **Long Weekends**. With two interfaces enabled, choose a panel or the native editor. With one, it opens directly. With neither, the native editor opens. Changes are sequential. Each window starts from the last confirmed rules.
6. In [the small example](../mods/LongWeekends/Lua/ui.lua), change the checked year length from four to six by editing the configuration in [ui.json](../mods/LongWeekends/Lua/ui.json). Close and reopen the panel. The same executable uses the new value.

The [Game Rules script](../mods/GameRules/Lua/ui.lua) supplies all 38 setting definitions, ten presets, randomization, five setup pages and the in-game action page. Rust supplies reusable widgets, the locomotive picker, level and file dialogs, checked commands and the existing simulation. The native editor and command-line presets remain available for comparison.

## Write a panel

Create `mods/MyPanel/Lua/ui.json` with a unique ID. IDs use the same rules as gameplay scripts. The folder can also include a separate gameplay manifest. Enabling a folder enables both entry points.

```json
{"api":1,"id":"MyPanel","config":{"factor":2}}
```

Put this in `mods/MyPanel/Lua/ui.lua`. A script returns the layout and, on an edit, an optional partial update to the draft.

```lua
local change
if event.id == "output" then
    change = {production = draft.production == config.factor and 1 or config.factor}
end

return {
    title = "Production tools", compact = true, patch = change,
    tabs = {{label = "Economy", rows = {
        {items = {{id = "output", label = "Boost production",
                   checked = draft.production == config.factor}}}
    }}}
}
```

Each evaluation starts in a fresh Lua 5.4 environment. The form is cached between inputs. A user edit sends the control ID and one-based index, then the host evaluates the form again against the updated draft with an empty event ID. Never rely on Lua locals surviving an edit. Scripts have `assert`, `error`, `ipairs`, `type` and `money(integer)`. There is no arbitrary filesystem, drawing or mutable game access.

| Input | Meaning |
| --- | --- |
| `draft`, `defaults` | Copies of the current and standard [native settings](../crates/smr-game/src/rules.rs). Pairs are Lua arrays in player, rival order, except growth which uses city, industry. Enum settings are zero-based. |
| `event.id`, `event.index`, `event.seed` | Empty ID for rendering. Named input on edits, one-based choice or 1 for a button. Seed is private to this window. |
| `choices`, `config` | Last selected dropdown indices by ID and manifest configuration. Choices are temporary and clear after skips and rival removal or takeover. |
| `game` | Absent during setup. During play includes year, month, routing, unlimited, over, auction, can_add, players, cities and industries. Players expose id, name, cash and trains. Places expose id, name and level. Use the supplied IDs for commands. |

## Form reference

- Supply a title and one to eight tabs. Each tab has a label, optional two column headings in `columns` and up to eleven rows. `changes` is a count shown on the tab, `notice` a warning above the rows, and `split` the width of the labels in percent, 15 to 60 with 26 as the default.
- A row supports label, tip, changed and up to six items. The tip stands below the label, and in a tooltip when it does not fit. `heading` begins a named group of rows. `reset` is an event ID: while the row is changed it has a Reset button that sends this event. Your script returns the patch.
- An item has a unique event `id` or one native `command`. Use `label` for buttons, `checked` for checkboxes or `options` and one-based `selected` for dropdowns. Optional `disabled` and `tip` apply to all three.
- Options are a drop-down list unless `style` says otherwise. `"slider"` suits two or more options that go from the least to the most. Set `normal` to the one-based standard option to mark it. A row holds two sliders at most. `"segments"` shows two to four options as buttons side by side. Both send the same event as a list. Keep a list where the first option means no limit.
- Use `compact=true` for small panels with at most five rows and no header or locomotive picker. A full window supports `level=true`, a toolbar of up to four items and up to 64 named presets. Presets contain a name, values over the standard settings and an optional short `about` text. User files appear alongside these presets. Define presets when the window opens.
- A tab with `engines={sides={"You","Rivals"},select="Select All",clear="Clear All"}` includes the native filterable locomotive list and up to two extra rows. Bulk edits apply only to the filtered list. At least one engine must remain on each side.
- Return `patch` only on a named input. Unknown fields, invalid types and values outside the native limits fail the edit. Use the list widget to change engine exclusions. Set `reset=true` to start from standard rules before a patch. OK uses the existing native rules application path. Starting cash affects new games only.
- Each file has a 128 KiB limit. Each evaluation has an 8 MiB VM budget and a million-instruction hook. Output traversal is bounded to 16 levels and 512 KiB including bookkeeping. Use dense lists, strings up to 1,024 bytes and IDs up to 64 bytes. This in-process prototype has not been security audited.

## Player-triggered commands

Use an item such as `{label="Add funds", command={op="cash",player=p.id,amount=100000}}`. Describing it has no effect until the player activates it. Only the two file dialogs are available during setup.

| Operation | Arguments or effect |
| --- | --- |
| `save_preset`, `delete_preset` | Open the native name or confirmation dialog. No script-supplied paths. |
| `cash`, `renew` | Active player ID in `player`. Cash also takes a signed `amount` of up to ten million in either direction. |
| `add_rival`, `remove`, `take_over` | Adding needs a free slot. Removal and takeover require a live AI player ID in `player`. |
| `resize`, `fill` | Pass a city or industry ID in `place`. Resize takes a boolean `larger`. |
| `news`, `mayor`, `patent` | Request an event, offer or patent auction using the game's normal conditions. |
| `skip` | Pass 1–300 months in `months`. The host advances in batches until finished or game over. |
| `routing`, `unlimited` | Use a two-item dropdown for Easy or Medium and a checkbox for unlimited money. |

## Verify

```sh
cargo test --locked -p smr-game --lib interface
cargo test --locked -p smr-game --lib -- --include-ignored interface scripting rules:: now::
python3 .github/scripts/check-lua-window.py target/debug/smr-game
```

The latter two checks require the original game data. The Python check uses temporary profiles and copies of the mods, clicks OK and Cancel, inspects both quick saves and changes the second panel's code without rebuilding. See the [implementation plan](plans/2026-12-29-002-lua-rules-editor-plan.md) for scope and rollback.
