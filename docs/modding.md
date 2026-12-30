# Modding guide

Mods work in Extended. A mod is a folder with some of these files:

```
MyMod/
├── about.txt
├── off.txt
├── CustomAssets/
├── Resource/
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

## Historical Industry Progression

Copy [HistoricalIndustryProgression](../mods/HistoricalIndustryProgression) into your Extended mods folder.
Enable **Historical Industry Progression** in **Mods & Maps** and start a new game. This requires an
Extended build with support for `Lists/IndustryProgression.json`. The mod ships disabled. Classic
uses its own executable and ignores this folder.

The dates are gameplay choices for industrial-scale trade. On maps with the relevant goods, steel
mills and steel-based arms production open in 1856, oil wells and refineries in 1859, power plants in
1882 and automobile factories in 1896. Coal remains available throughout. A furniture plant can still
supply manufactured goods before the first refinery opens.

The map keeps its planned sites. When their year arrives, rural industries open and city industries
open if the city still has a free lot and no duplicate. You can use the lot before then.
Cities still need to reach the size that demands each good. Rivals use the same sources, customers
and cargo as the player. Calendar skips and later starts also apply the schedule.

Switching the mod on or off affects new games only. Saves stay at version 2. The optional
`mod_data.IndustryProgression` section stores its own version, the combined schedule, the current
year and unopened sites. This build preserves other mods’ entries when saving. Ordinary games
omit `mod_data` when it is empty.

Keep a copy before using an older Extended build. It can open the active map but cannot run
the schedule, and saving there drops the mod data.

### Making another schedule

Add `Lists/IndustryProgression.json` to your own mod. Use exact internal names from the scenario's
goods and industry lists. Each entry gives the first calendar year the item can appear.

```json
{
  "goods": { "Automobiles": 1908 },
  "industries": { "Power Plant": 1882 }
}
```

Either section can be omitted. Higher-priority mods replace individual dates. An industry waits for
its own date and every input and output it lists. A product also waits for the earliest industry
type that can make it, unless a city can produce it directly. These rules apply across production,
city recipes, freight orders, markets, goods events and patent auctions. They do not rewrite scenario
goals or deadlines. Check that the schedule leaves enough time to play each era.
