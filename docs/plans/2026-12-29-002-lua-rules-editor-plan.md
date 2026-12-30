# Plan for a Lua rules editor in Extended

Analysis coverage — ✓ editor, command handlers, options, mod discovery and saves read at 7acac8f · ~ graph predates Lua, callers checked against source · ✓ PR #13 and its prototype plan · ✗ no CONCEPTS.md or docs/solutions · ✗ runtime parity pending.

## 1. Problem

Prove that a mod author can reproduce the complete player-facing rules editor, then change its behavior without rebuilding. A second independently selectable mod must use the same API. A Lua file listing prices for a Rust editor would fail this test.

## 2. Current state

Branch `khallmark/lua-rules-editor` starts from `khallmark/historical-industry-progression` at 7acac8f. Paths below are relative to `crates/smr-game/src/`. Rust 2024, minimum 1.95, macroquad 0.4.16 and vendored Lua 5.4 via mlua.

| Source | Contract |
| --- | --- |
| `menu.rs:141–414`, `main.rs:1116–1136,1906–1953,4126–4136` | Customize, Ctrl+R, menu and scripted entry. New game sets rules before starting cash and AI. |
| `rules.rs:14–64,171–345,378–485,540–564` | Two engine controls, nine Money, nine World, eight Trains, ten Rivals. Ten presets. Tidy, recalculate trains, calendars and event timers, invalidate AI plans, restrict sales. |
| `rulesui.rs:26–112,176–364`, `enginesui.rs:203–495` | OK/Cancel draft, Train Table restrictions, filtered list and two sides, named JSON presets and randomization. |
| `nowui.rs:30–205`, `now.rs` | Immediate commands survive Cancel. Time advances in bounded batches. |
| `scripting.rs:61–94,125–189,225–258`, `options.rs:561,970`, `game.rs:632–706` | Explicit opt-in, fresh bounded VM, gameplay scripts tied to saves, native rules saved independently. |

```text
Enabled interface mod → bounded Lua on open/input → validated window + one user action
                       ↑ snapshot and draft           ↓
Native widgets ← cached description            draft / checked simulation command
                       ↓ OK                           ↓ immediate
                  existing Rules + difficulty → game → ordinary save
```

## 3. Out of scope

Classic, changes to the first prototype branch, automatic execution of downloaded code, a general drawing language, network play, new simulation algorithms, changing the save envelope, merging or releasing. Retain the native editor for comparison and when no suitable mod is enabled.

## 4. Assumptions

- [VERIFIED] Presets and active rules already serialize independently. Native CLI and simulation consumers still use them.
- [VERIFIED] Lua gameplay callbacks alone cannot populate the pre-game menu or edit a loaded ordinary game.
- [LIKELY] One explicitly selected window at a time and user-driven edits suffice. Multiple windows share the native selection dialog. Only OK replaces current rules, so edits start from the last confirmed settings. No background modifiers or implicit ordering.

## 5. Phased plan

1. **Separate optional interfaces from saved gameplay.** First test API 1 alongside a disabled, enabled, malformed and missing interface in `scripting/tests.rs`. In `scripting.rs` and new `scripting/interface.rs` discover opted-in interface manifests separately. Use the same bounded file reader, text-only VM and allowlist. Validate IDs, counts, input and output. An interface must never enter required save IDs. Verify with `cargo test --locked -p smr-game --lib scripting`. Revert this isolated loader if ordinary save tests change.
2. **Build a reusable form contract.** In `scripting/interface.rs` test a tiny unrelated window first. Pass copied rules, defaults, available objects, event and selections. Lua defines tabs, labels, tooltips, controls, actions and presets. Bind edits to validated rule fields or local choices. Reject unknown keys, invalid types, stale targets and out-of-range values before mutation. No filesystem or mutable Game in Lua. Test malformed forms, bounded loops and two independent mods with `cargo test --locked -p smr-game interface`. Remove the unused contract to roll back.
3. **Port the editor.** Compare all 38 controls and ten presets with native fixtures before populating `mods/GameRules/Lua/main.lua`. Move selection logic, formatting, bounds choices, reset and Surprise Me into Lua. Preserve asymmetric cash, excluded engines and randomization exceptions. In a new generic renderer reuse native widgets, engine filters, draft safety, file naming and delete confirmation from `rulesui.rs`. Support separate player and rival lists, visible-only bulk changes, changed indicators, level restrictions and saved custom presets. Check `cargo test --locked -p smr-game rules` plus fixture comparisons. Disable this folder for rollback.
4. **Implement Right Now as a live tab.** Test selected IDs and immediate vs deferred edits before exposing commands. Lua specifies targets, button labels, conditions, cash amounts, renewal, rival management, place resizing and storage, news, offers, patents, time steps, routing and unlimited money. Native code checks targets, invokes existing Game methods and caps time work per frame. Refresh after each action. Reject actions in setup. Verify `cargo test --locked -p smr-game -- --include-ignored interface now::`. Roll back by disabling the interface. Use disposable saves because immediate actions persist.
5. **Connect and prove independence.** In `menu.rs`, `main.rs` and `rulesui.rs` use the same entry points before and during play. Keep native fallback selectable. Add another working mod under `mods/`, document the contract in `docs/modding.md`. Change one example on disk and run the same executable again. Verify both screens, with and without the historical mod. Remove the new dispatch to revert. Preserve old JSON, CLI and version 2 saves.

## 6. Risks

| Risk | Probability | Impact | Mitigation |
| --- | --- | --- | --- |
| Invalid mod mutates game or blocks loading | Medium | High | Separate discovery, validate before dispatch, isolate failed UI and return to native |
| Cancel undoes a cheat or applies a draft | Medium | High | Split immediate effects and deferred edits, test both together |
| Repeated work stalls frames or skips trigger duplicate side effects | Medium | High | Cache forms, no VM per frame, consume each click once, batch skip |
| Content-specific Rust API | High | High | Independent example, test editing a Lua control and action with the same binary |
| Changed engine and AI behavior | Medium | High | Reuse set_rules and change_rules, compare native fixtures plus real saves |

## 7. Work order

`loader → contract → editor + commands → integration → review`. Fixtures and Lua content can be prepared separately after the contract. VM, event and renderer changes share state and need sequential integration.

## 8. Validation strategy

Run `cargo fmt -- --check`, `cargo clippy --locked -p smr-game --lib --bins`, `cargo test --locked -p smr-game`, focused ignored game-data tests, `sh .github/scripts/check-tree.sh` and `git diff --check`. Smoke test fresh and existing games in isolated profiles. Exercise every tab, Cancel, level changes, filtered tick lists, custom files, invalid selection, event commands and time across January. Save, disable the interface and reload. Check a second mod and API 1 together. Inspect the final branch diff against 7acac8f. No deployment bake for a fork prototype.

## 9. Execution guidance

As of 2026-12-29 use GPT-6 with high reasoning for lifecycle, command validation and review, medium for fixture conversion and documentation. Runtime and visual checks require the executable and game data.

## 10. Confidence

Initial estimate 75–90% for functional parity. The biggest unknowns are native widget behavior and bounded script output. Independent example, live action tests and visual comparisons would narrow that range.

### Design review amendments before implementation

Adversarial review lowered the estimate to 70–85%. Use a distinct `Lua/ui.json` entry point and `Lua/ui.lua` so even a malformed optional UI cannot break gameplay loading. Bound expanded Lua tables including repeated references. A description can declare actions, but only explicit player input can execute one. Validate active IDs again on dispatch, cap skip duration and use checked cash arithmetic. Keep file paths entirely in native dialogs. Use a separate deterministic UI random source so opening a window cannot reseed simulation randomness. No automated reviewer role was available for this planning pass, so the design review was performed inline.
