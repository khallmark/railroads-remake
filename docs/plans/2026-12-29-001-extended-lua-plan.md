# Plan for an Extended Lua gameplay prototype

Coverage — ✓ PR #13 and issue #12, source and local game fixtures · ~ graph index predates the PR, callers cross-checked with source search · ✗ no CONCEPTS.md or docs/solutions · ✓ Rust 1.95 workspace and mlua metadata · ~ runtime and cross-platform behavior require tests.

## 1. Problem

Changing how the economy works requires recompilation. Give the maintainer a small, runnable experiment where removing one mod folder removes every historical rule. The same executable must accept a different rule invented after compilation.

## 2. Current state

Line references are relative to `crates/smr-game/src/` at 606021f. Classic is on a different branch.

| Location | Current responsibility |
| --- | --- |
| `files.rs:170–313`, `options.rs:495–556` | Folder discovery, priority and user toggles |
| `world.rs:216,638`, `progression.rs:1–191` | Parse a particular schedule, propagate dates, withhold sites, activate producers and issue news |
| `game.rs:219–225,384–445,569–701,2398–2426`, `goals.rs:478–491` | Start, save, load, annual turn and later start |
| `main.rs:1066–1148` | Builds a throwaway game even on load |
| `producers.rs:79–109`, `ai.rs:597–610,1924–1936`, `events.rs:320–354,505–520` | Recipes, rival planning and event selection already consult shared availability |
| `progression.rs:192–400`, `ai.rs:2450–2478` | Tests currently manufacture a Rust schedule |

```text
Enabled folders → event snapshot → isolated Lua per mod → validated decisions + private state
                                                              ↓
Core simulation ← cached availability and site operations ← combined decisions
       ↓
City recipes, markets, train orders, construction, AI, reports
```

## 3. Out of scope

Classic, native plugins, arbitrary editing of game objects, hot reload, networking, a mod marketplace and a stable public API. No original game assets or scripts in saves. No migration promise for unpublished PR snapshots.

## 4. Assumptions

- [VERIFIED] The target is an opt-in prototype against Extended. Existing asset mods and ordinary version 2 saves must keep working.
- [VERIFIED] Terrain and site layout are generated before producers. Only the engine can safely materialize a planned site or update indices.
- [LIKELY] A small event API with additive changes after start can demonstrate compelling rules without removing cargo from moving trains. The review should decide whether to expand that contract.

## 5. Phased plan

### A. Establish the script boundary

Add failing tests for a folder with only `Lua/mod.json` and `Lua/main.lua`, duplicate IDs, unsupported API versions and disabled code. Extend `files.rs` discovery and default scripts to off. Use a stable manifest ID, API 1 and optional configuration. Add vendored Lua 5.4 via mlua to `crates/smr-game/Cargo.toml` and update the lockfile and notices. Use fixed paths, bounded reads and no script-supplied filenames.

In `scripting.rs` create a fresh VM per mod per event. Execute text only in an allowlisted environment. Bound memory, instruction count, state depth and output size. Exclude OS, files, networking, debug, native modules, dynamic loading and randomness. Reject malformed results. Expose a copied snapshot and namespaced state. No Rust references outlive an event.

Done when `cargo test --locked -p smr-game --lib scripting` covers startup, isolation, errors and limits. Roll back by reverting the runtime and dependency changes together.

### B. Connect simulation and saves

Write tests for two mods vetoing the same good, failed callbacks, save reload and foreign data. In `world.rs`, `game.rs`, `goals.rs` and `main.rs`, dispatch new game, load, later start and year change. Include city levels, industries with inputs and outputs, goods, city products and planned sites. Accept only explicit blocks on goods and industry types, held site IDs, messages and JSON state. Lua chooses all restrictions, site membership and announcements.

Combine vetoes in stable order. Start before creating producers. After play starts allow restrictions to relax only. Apply fully validated decisions together. On a runtime error keep the last good state and surface the failure. Use indexed lookups in hot paths. Reconcile only newly available recipes, sites, markets and rival caches. Keep lot, duplicate and track checks in Rust.

Keep save version 2 and optional `mod_data`. Save script identities, private state and host-owned site handles. Load only enabled, installed scripts required by the save. Never run code from a save. Explain missing dependencies and stop loading. Ignore newly enabled scripts for existing saves. Preserve unknown sections across foreground and background writes.

Done when `cargo test --locked -p smr-game --lib scripting` covers lifecycle and save invariants. Roll back with the old executable and copies of pre-prototype saves. Older builds discard unknown fields on resave.

### C. Move policy and prove independence

Delete `progression.rs`. Move schedule resolution, alternatives, site selection, notification wording and state schema into `mods/HistoricalIndustryProgression/Lua/`. Reuse scenario tests against the actual script. Provide a second independent example with a city-size rule and no dates. Document the API, limitations, sample and reproduction in `docs/modding.md`.

Done when the same shipped binary runs both examples separately and together, all original-data tests pass and production Rust has zero historical identifiers. Roll back examples by disabling them for new games. B and C ship together to avoid a gap in the existing PR.

## 6. Risks

| Risk | Probability | Impact | Mitigation |
| --- | --- | --- | --- |
| Untrusted or runaway script | Medium | High | Explicit enablement, minimal globals, resource caps, malformed and cyclic return tests. Prototype for trusted mods only |
| Lost save state or disabled code running | Medium | High | Persist IDs and private data, validate before applying, require missing mods explicitly |
| Stale AI routes or wrong customers | Medium | High | One cache for everyone, both AI modes and real boundary tests |
| Library portability or slow events | Medium | Medium | Vendored build, CI, bounded event cadence and no VM in queries |

## 7. Parallel work streams

```text
A runtime contract → B host integration → C full scenario checks → maintainer demo
                  ↘ C Lua examples + docs ↗
```

Examples and documentation can proceed once the API is fixed. Save, world and event changes share data structures and need one integration path.

## 8. Validation strategy

Run `cargo fmt -- --check`, `cargo clippy --locked --workspace --lib --bins`, `cargo test --locked --workspace --lib --bins` and `cargo test --locked -p smr-game --lib -- --include-ignored scripting progression` with SMR_GAME_DIR set for original-data tests. Run `sh .github/scripts/check-tree.sh` and scan the outgoing diff. Compare Northeast in 1830, 1859 and 1896 with identical settings. Expect 47, 47, 47 sites without mods and 31, 41, 47 with history. Check both AI strategies, a real December rollover, a save round trip and absent dependencies. Try the alternative Lua rule with the exact same executable. Manually assess menu clarity and news in a fresh game before treating the prototype as release-ready. No deployment or live telemetry.

## 9. Implementation guidance

Review the VM boundary and save lifecycle first. The sample scripts exercise the contract through the same loader. Try changing a condition in the city script before considering a larger API. Interactive play and maintainer feedback are needed to assess usability.

## 10. Confidence

70–80% after adversarial review (initially 75–85%). The review identified three integration traps. The placeholder game in the load path must skip startup scripts. A changed script must reproduce its saved decisions on load before play continues. Lua tables must be bounded during conversion, including aliases and cycles, before general JSON decoding. Main uncertainty is how much generic site lifecycle support is necessary. A same-binary demo and passing legacy-save and real AI tests would raise confidence by about ten points.
