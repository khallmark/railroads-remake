# City geography in Extended

**Original city placement** is the default for new games. It keeps the scenario
coordinates and normal generation of additional towns and industries. A new
Tutorial always uses Original. Existing saves retain their placement flags.

**Enhanced city placement** is optional. Select it in Scenario Setup or pass
`--enhanced-city-placement` on the command line. Setup remembers the choice
when starting a game. The old preference could mean either an explicit choice
or an automatic default, so existing players must opt in once. The older
`--original-city-placement` flag still selects Original and takes precedence.

With both randomization boxes off, the eight geographic scenarios below offer
corrected sites and regional towns. The 2× map keeps the 1.5× additions and
adds the rest of the region's list. The seed can still change town size,
orientation and industries.

Scenario Setup shows the authored picture for a fixed 1× Original map.
For larger maps, Enhanced placement, either randomization option or a missing
picture, the preview uses the same layout and seed as the game. Hover over a
marker in a generated preview to see the city's localized name.

The original game maps compress distances, simplify rivers and omit some waterways.
An atlas site is an approximation chosen for that map. The reference points were
compared with [GeoNames](https://www.geonames.org/export/) city coordinates
([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)) and
[Natural Earth](https://www.naturalearthdata.com/downloads/10m-physical-vectors/)
coastlines, lakes and rivers. Matching the bank of a river, finding dry ground for a
station and leaving room between neighbours can outweigh a closer latitude and
longitude fit. The game labels “Weis” and “Pozan” were interpreted as Wels and
Poznań. Vaduz provides the reference point for Liechtenstein. Original city tags
and display names stay intact for scenario goals and localization.

| Scenario | Fixed cities | Extra at 1.5× | Extra at 2× | Placement checks |
| --- | ---: | ---: | ---: | --- |
| Northeast U.S. | 23 | 12 | 23 | Manhattan, Delaware River, Susquehanna, Cape May peninsula |
| Midwest U.S. | 17 | 9 | 17 | Great Lakes shorelines and the Ohio River |
| Northwest U.S. | 13 | 7 | 13 | Puget Sound, Strait of Georgia, Columbia and Snake rivers |
| Southwest U.S. | 12 | 6 | 12 | Pacific coast, Colorado River and Sierra Nevada |
| Great Britain | 21 | 11 | 21 | Thames, Mersey, Severn and Channel coast |
| France | 18 | 9 | 18 | Seine, Loire, Rhône and Atlantic coast |
| Germany | 23 | 12 | 23 | Elbe, Rhine, Danube and Alpine approaches |
| Southeastern Europe | 21 | 11 | 21 | Danube, Black Sea, Bosporus and Aegean |

Older Enhanced Tutorial saves keep their corrected sites and factory offsets.
Fictional maps keep their generator. Two shoreline sites move slightly inland on
their original landmasses, Alexia on Island Hopping and Daneker on Fiery Axis.
The Santa scenario and blank editor template are outside this list.
Player maps and randomized games bypass regional placement.
Saves that predate the audit keep the generator
they started with, including the earlier Manhattan-only correction when present.

## Maintaining locations

[The region tables](../crates/smr-game/src/geography.rs) identify corrections by
scenario, city tag and original XML coordinates. The last pair is a column and row
on the 601-sample atlas, measured from the northwest corner. The playable area
runs from 90 to 510 on each axis. Fixed and added sites are set before stretching.
The multiplier applies once to their displacement from the centre.

Keep table order and coordinates stable for saves. Version future site changes in
the saved layout. With the game files available, check the sites at all three sizes
using the following command.

```sh
cargo test -p smr-game --lib geography:: -- --include-ignored
```
