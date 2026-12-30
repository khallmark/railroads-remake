# Changes in Extended

Extended includes everything from Classic. It is experimental and less tested.

- Up to 10 AI players
- Improved AI that compares the profit of lines, trains and stations
- Two larger map sizes
- Custom maps
- [Mod support](../README.md#mods)
- Trains plan their way and wait less for each other
- Difficulty and rules for engines, prices, trains and AI players, with 10 presets (`Customize...` before play, `Ctrl`+`R` in game)
- Changes to a running game: add cash or a rival, grow a city, skip time
- Engine list with filters and estimated profit on the selected route
- Larger zoom range

## Display and atmosphere

Open **Options → Graphics** and select **Full Screen** to use the display's full drawable resolution.
On macOS this uses a borderless window, including the area beside the camera housing.
Turn it off to return to the previous window. On a Mac, window sizes are in points and the
fullscreen readout is in pixels.

**Interface Scale** changes the menus and HUD while keeping the world at full resolution.
Auto aims for a layout about 1280 units wide on large displays. The current percentage shows
what fits after leaving enough room for the game's fixed dialogs. **Water Reflections** needs
Medium or High shader quality.

In **Options → Atmosphere**, choose noon, dawn, sunset, night or a 3, 10 or 30 minute day.
Dynamic Lighting moves the light source with the time of day. Enable shadows in Graphics to see
the shadows move too. Town Lights adds warm points of light after dark.
On a Mac with Native Metal, the light moves every frame during a cycle. The cached shadow
map updates every eighth of a degree. Noon, dawn, sunset and night keep the light fixed.

Choose clear skies, mist, rain, snow or changing weather and adjust the intensity.
The clock and weather pause with play. Their phase belongs to the current session and is excluded from saves.
Loading another save within that session keeps the phase. The effects are cosmetic.
Noon and Clear give the original daytime conditions.

### Optics

Use **Options → Optics** for the following controls. They start off or at the original resolution.

- **Anisotropic Filtering** keeps angled textures sharper, up to 16× where supported.
- **Reflection Resolution** sets the shoreline reflection texture to 512, 1024 or 2048 pixels per side.
- **Ray-Traced Water** is an experimental Mac option, off by default. Select **Native Metal**,
  enable **Water Reflections** and choose Medium or High shader quality under Graphics.
  On a supported Mac, each visible patch of water reflects rays from the wave normals against
  shoreline and bridge triangles. The mirrored view supplies color, including moving trains.
  Planar reflections continue while geometry builds or if the GPU cannot trace rays.
  Water-heavy views can cost extra GPU time. Turn the option off to compare the same scene.
- **Ray-Traced Ambient Occlusion** darkens recesses and the ground near structures.
  **Ray-Traced Shadows** traces toward the current sun or moon for short-range shadows.
  These independent options start off and require a Mac with Native Metal ray tracing.
  They share a scene built from terrain, bridges and city buildings. The renderer traces
  at reduced resolution and uses depth to reconstruct the lighting at display resolution.
  Keep Shadow Quality on for moving trains, trees and other casters outside that scene.
  The normal shadow maps remain active during a rebuild or if tracing is unavailable.
- **FXAA** smooths contrast edges in the rendered scene. You can combine it with the hardware
  anti-aliasing setting under Graphics.
- **Depth of Field** is a single switch. The lens focuses on the camera target at f/8.
  Close views soften objects in front of and behind that plane. Zoom out and more of
  the map stays sharp. A previous nonzero slider setting enables it automatically.
- **Camera Motion Blur** follows the camera as
  you pan, zoom or rotate. It does not track the speed of individual trains.
- **Distance Fog** fades distant scenery. **Volumetric Lighting** samples the air between the
  camera and visible surfaces, taking height, sunlight and the cloud layer into account.

Move a slider fully left to turn that effect off. For a sharper picture, start with anisotropic
filtering and 1024 reflections. Try Low volumetric lighting before High at full Retina resolution.
The lens effects run before the HUD. They require a readable scene depth buffer.
