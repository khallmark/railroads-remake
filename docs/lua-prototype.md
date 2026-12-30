# Extended Lua prototype

Two independent examples use one executable. Keep the mods folder beside the application. The game needs the original data. Only enable scripts from trusted authors. Use a fresh profile or copies of your saves for this experiment.

## Five-minute maintainer demo

1. Start Northeast in 1830 with both examples off. Open a city with a free industry lot and check the factory list. The original economy allows automobile factories.
2. Enable **Historical Industry Progression** in **Mods & Maps**. Start a new Northeast game. Check the construction list, the goods report and a metropolis. Automobiles are absent from all three. Coal and manufactured goods still trade.
3. Skip ahead through 1856, 1859, 1882 and 1896. Steel, oil, power plants and finally automobiles become available. A planned city factory needs an unused lot. A city must still be large enough to demand the product.
4. Save and reload. Disabling a required Lua mod produces an actionable load error. Re-enable it to resume. Loading an ordinary save with a new mod enabled keeps the old game unchanged.
5. Disable the historical mod and enable **Metropolis Market**. Start again. Now three metropolises are enough to open the automobile market in any year. Increase city sizes in Game Rules and cross January. With both mods enabled both conditions must be met.

## Try changing the rules

Open `mods/MetropolisMarket/Lua/main.lua`. Change `city.level >= 3` to `city.level >= 1` and start a new game. This counts towns as well as cities. There is no rebuild step. Restore the line before replaying an existing game. A script must reproduce its saved decisions on load.

The Lua API is experimental. The host retains the planned geometry and validates lot capacity. Lua chooses which goods and industries to block, which sites to withhold and when to release them. The engine applies the resulting availability consistently to the player, rivals and simulation.

## Reproduce from the source tree

Use a patched game installation. Set `SMR_GAME_DIR` if automatic detection fails. With Rust 1.95 or newer and a C compiler, run these commands from the repository root.

```sh
cargo test --locked -p smr-game --lib -- --include-ignored scripting progression
cargo build --locked --release -p smr-game
export SMR_MODS_DIR="$PWD/mods"
target/release/smr-game
```

To compare saved maps without changing preferences, use temporary profiles. On macOS or Linux with the headless prerequisites installed, run the following after building. The two JSON files contain the active industries, actual producer recipes and version 2 save metadata.

```sh
demo=$(mktemp -d)
mkdir "$demo/off" "$demo/on"
echo '{"check_updates":false}' > "$demo/off/options.json"
echo '{"check_updates":false,"lua_enabled":["HistoricalIndustryProgression"]}' > "$demo/on/options.json"
for profile in off on; do
    target/release/smr-game --headless --size 1000x720 --frames 3 --scenario US_East --year 1830 --ai 2 \
        --user-dir "$demo/$profile" --save "$demo/$profile.json"
done
```

| Northeast, two rivals | Active sites | Automobile factories |
| --- | ---: | ---: |
| 1830, both off | 47 | 3 |
| 1830, historical | 31 | 0 |
| 1859, historical | 41 | 0 |
| 1896, historical | 47 | 3 |
| 1831, city rule only | 44 | 0 |
| 1831, city rule edited to count towns | 47 | 3 |

## Feedback requested

- Is the event and veto model easy to reason about for another gameplay rule?
- Does requiring installed scripts on load fit how players share saves?
- Is the cost of a vendored Lua dependency reasonable for Extended?

The prototype has no public compatibility guarantee. Earlier builds ignore Lua state and can drop it on resave. The demo ZIP is a local Apple Silicon build with an ad hoc signature.
