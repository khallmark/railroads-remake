# Modding guide

Mods work in Extended. A mod is a folder with some of these files:

```
MyMod/
├── about.txt
├── off.txt
├── CustomAssets/
├── Resource/
├── Lua/
├── Lists/
└── UserMaps/
```

| Path | Description |
|---|---|
| `about.txt` | The first line is the name of the mod, the rest is its description |
| `off.txt` | If this file exists, the mod is disabled by default |
| `CustomAssets` | Models, textures and sounds. They are used instead of the files in `Assets` of the original game. Keep the same subfolders as in `Assets` |
| `Resource` | The same for the `Resource` folder of the original game |
| `Lists` | New or changed entries for the lists of the game, such as `RRT_Trains.xml` |
| `Lua` | Optional [interface](lua-windows.md) or [gameplay](#lua-gameplay-prototype) script and manifest, disabled by default |
| `UserMaps` | Custom maps that come with the mod |

## Lists

A file in `Lists` has the same name and format as in the original game, but contains only the entries you add or change. To
change an existing entry, its name and the changed fields are enough. Several mods can change the same list.

Supported files include `RRT_Trains.xml`, `RRT_TrainCars.xml`, `RRT_Goods.xml`, `RRT_Industries.xml`, `Audio3DScripts.xml` and
`Names_ENU.xml`.

## Example: a new engine

Put the model (`.kfm`, `.nif`) and its textures (`.dds`) in `CustomAssets`, then add the engine to `Lists/RRT_Trains.xml`:

```xml
<RRTTrains>
  <Train>
    <szName>TAG_NAME_MY_ENGINE</szName>
    <Year>1950</Year>
    <szModel>MyEngine.kfm</szModel>
    <MaxSpeed>12</MaxSpeed>
    <Cost>150000</Cost>
    <MaintenanceCost>3500</MaintenanceCost>
    <!-- the other fields are the same as in RRT_Trains.xml of the game -->
  </Train>
</RRTTrains>
```

The name shown in the game goes in `Lists/Names_ENU.xml`:

```xml
<Names>
  <TextKey><Tag>TAG_NAME_MY_ENGINE</Tag><Text>My Engine</Text><Gender>M</Gender></TextKey>
</Names>
```

## Lua gameplay prototype

See the [maintainer demo](lua-prototype.md). This experimental API runs in Extended. Keep the
mod in a folder of its own and enable it in **Mods & Maps**. Only use scripts from authors you
trust. A mod with a Lua manifest has a `[Lua]` label and starts disabled even without `off.txt`.
The `lua_enabled` option stores these choices separately from asset toggles.

### Create a mod

Give the folder a name such as `CityNews`. Put this manifest in `CityNews/Lua/mod.json`.

```json
{
  "api": 1,
  "id": "CityNews",
  "config": { "level": 3 }
}
```

Use a unique ID of 1–64 ASCII letters, digits, dots, underscores or hyphens. Keep it stable across
releases. The optional config object is copied into each call. Put the code in `CityNews/Lua/main.lua`.

```lua
if game.event == "start" then state.reported = false end
if game.event == "year_changed" and not state.reported then
    for _, city in ipairs(game.cities) do
        if city.level >= config.level then
            notify(city.name .. " has reached the target size.")
            state.reported = true
            break
        end
    end
end
```

Start a new game. The first January with a qualifying city emits one news item. Local variables
last one invocation. Only `state` persists. Changes to script files take effect when opening a game.

### API 1

The host evaluates the script in a fresh Lua 5.4 environment for each event. Every script sees
the same snapshot. Lists use `ipairs` in stable order. Editing the snapshot has no effect on the game.

| Input | Contents |
| --- | --- |
| `game.event` | `start` before producers exist, `start_changed` for a chosen starting year, `year_changed` each January, `load` when restoring the script |
| `game.year`, `game.cities` | Calendar year and records with `name` and `level` (0–3 on the standard maps) |
| `game.goods`, `game.city_products` | Internal names of goods and of products with a direct city source |
| `game.industries` | Types with `name`, `inputs` and `outputs` |
| `game.sites` | Planned sites with `id` and `industry`. All at startup, then only those still held |
| `state` | This mod’s saved record. Use string keys and nested records, finite numbers, booleans or UTF-8 strings |

Each event declares the **complete set** of restrictions still wanted by this mod.

| Call | Effect |
| --- | --- |
| `block_good(name)` | Exclude a good from trade, recipes, demand, prices, rival plans, events and train orders |
| `block_industry(name)` | Prevent construction of an industry type. Hold any planned sites of this type too |
| `hold_site(id)` | Withhold a planned site. Stop issuing this call to release it. A city still needs an available lot and no duplicate |
| `notify(text)` | Send one news item up to 1,024 bytes per event. Load messages are discarded |

Any mod can veto availability. Once play starts a mod may only relax its own restrictions. This
protects live trains, orders, auctions and producer indices. Scripts cannot remove active producers
or create arbitrary geometry. An error during startup or load aborts that operation. A bad annual
update leaves every mod’s previous decisions and state intact and reports the error.

### Saves and limits

Version 2 saves keep each script’s private data in `mod_data[id]` and shared site geometry and
decisions in `mod_data["@lua"]`. The save contains no code. Only scripts required by the save run
on load. Install and enable them first. Their load decisions must match the saved decisions.
An ordinary save stays ordinary even when a script is now enabled. Unknown mod entries are
preserved. Older builds can drop this section when saving. Use copies for prototype testing.

Only `assert`, `error`, `ipairs`, `type`, the above data and the four commands are exposed.
There is no file access, package loading, clock or random number API. The prototype accepts
up to 16 scripts. Each invocation gets 8 MiB of Lua memory and an instruction hook at one
million instructions. Manifest and source are each limited to 128 KiB. Private state has a
128 KiB budget including field overhead and a nesting limit of 16. This is an in-process
prototype for trusted scripts. It has not had a security audit.

## Historical Industry Progression

[The historical mod](../mods/HistoricalIndustryProgression/Lua/main.lua) computes dependencies,
allows alternative suppliers, chooses sites to hold, saves its schedule and writes announcements.
Its [manifest](../mods/HistoricalIndustryProgression/Lua/mod.json) sets illustrative trade dates
for steel and arms (1856), oil (1859), power plants (1882) and automobiles (1896). Coal and furniture
can still supply earlier markets. The mod leaves scenario deadlines alone.

[Metropolis Market](../mods/MetropolisMarket/Lua/main.lua) uses city growth alone. It checks at
startup and on calendar changes. With both scripts enabled, automobiles need both conditions.
