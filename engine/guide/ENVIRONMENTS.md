# Building environments with Aero

Start with a camera, add one recognizable object, and compare the same view after every meaningful change. Keep the project small enough that you can tell which edit caused a difference. This guide uses `aero` for the executable in `engine/target/release`.

## Start a scene

Run the following in an empty parent folder. The new game already has a camera. For an existing game, use its directory and skip the first line.

```powershell
aero new garden
aero environment garden --init
aero environment garden --apply
aero review garden --size=720x720
```

The geometry tool uses Python 3.9 or newer with the standard library. Set `AERO_PYTHON` to the interpreter if needed. `--init` creates a sample `environment.json` only if absent. With no options, `environment` checks the recipe and returns a JSON plan with IDs, triangle counts, world bounds in metres and proposed writes. `--apply` publishes changed meshes and the generated area of `start.aero`. An agent can call `environment` and `review` through the Aero MCP tool too.

Keep hand-authored entities outside the marked area of `start.aero`. Place manual overrides after the end marker, for example `set tower.model.profile=5`. A changed line inside the generated area blocks publication. A new model is written to its own versioned filename before the world is swapped. Old versions remain available. Commit the versioned files referenced by the active scene alongside its recipe.

## Control the geometry

This example shows six recipe types. Each name is a stable, lowercase entity ID. Models are Y-up, with their origin at `position`. The horizontal plane is XZ. The optional `yaw` is in degrees. Use a six-digit sRGB colour and a roughness from 0 to 1. A project seed combines with each ID, so changing one flower bed leaves neighbouring beds untouched.

```json
{
  "version": 1,
  "seed": 9,
  "objects": [
    {"id":"studio","kind":"facade","position":[-2,0,-10],"radius":2,"height":3.1,"arc":270,"start":40,"bays":16,"glass":"306874"},
    {"id":"tower","kind":"facade","position":[3,0,-16],"radius":2.4,"height":15,"floors":6,"bays":20,"taper":0.22,"overhang":0.29},
    {"id":"steps","kind":"stairs","position":[1,0,-8],"radius":1.2,"steps":19,"pitch":0.16,"turn":235},
    {"id":"pot","kind":"profile","position":[-1,0,-5],"rings":[[0,0],[0,0.14],[0.4,0.22],[0.42,0.19],[0.12,0.1]],"color":"bd7c54"},
    {"id":"rail","kind":"sweep","position":[0,0,-5],"path":[[0,0,0],[0,1,0],[2,1,0],[2,0,0]],"radius":0.028},
    {"id":"border","kind":"scatter","position":[-3,0,-4],"area":[2,1],"count":110,"height":0.28,"color":"6d962f","flowers":["ffbd41","fcf6e8"]}
  ]
}
```

| Recipe | Main controls | What to check |
| --- | --- | --- |
| facade | Radius, height, floors, number of bays, arc and start in degrees, taper, trim, overhang | The panes are shaded panels. Set `panes` to false for open frames. The top cap requires a full circle. |
| stairs | Centreline radius, rise per step in `pitch`, width, steps and total turn in degrees | Check the landing, rails and head clearance. This generates a visual mesh. Add collision geometry for a walkable staircase. |
| profile | Ordered pairs of height and radius, number of sides | A sequence moving up forms the outside. Reverse the direction for the inside. |
| sweep | Path points, sides, one radius or a radius per point | Avoid coincident points and abrupt reversals. |
| scatter | Width and depth in `area`, count, height, flower palette and four corner heights | Heights interpolate from the two low-Z corners to the two high-Z corners, X increasing within each pair. Ground on a complex surface needs smaller patches. |
| wall | Path of local XYZ points, width, block length, rise per course, courses, cap height, variation, mortar colour and a palette in `colors` | Use at least two points with different horizontal positions. Set `cap` to 0 for no cap. Split sharp corners into separate walls. The first point is at the foot of the wall. |

For example, this wall follows the elevation of a garden path. Add the object to the recipe's `objects` array.

```json
{"id":"edge","kind":"wall","path":[[-2,0,-2],[-2,0.3,-4],[-1.5,0.5,-6]],
 "width":0.33,"block":0.4,"rise":0.17,"courses":3,"cap":0.06,"variation":0.27,
 "colors":["99957e","b7b29f","777b6b"],"mortar":"454235","surface":"stone"}
```

Set `surface` to `standard`, `meadow`, `stone`, `timber` or `ceramic` on any recipe. Walls default to stone. Other recipes default to standard. Changing just the surface updates the generated entity and reuses its mesh. Stone, timber and ceramic grain follows the object's local axes as it moves or turns.

For large scenes split structures by use. A wall, its glazing, the planted terraces and the light fixtures can have their own material and be regenerated independently.

## Choose the surface deliberately

Set `model.profile` independently of glow and tint. Ordinary models use 0. This table applies to the supplied engine shaders. A project that replaces the relevant shaders can replace their behaviour.

| Value | Use |
| --- | --- |
| 1 | Grass blades with root-to-tip weights in UV.x from 0 to 1. Wind speed and direction come from the sky. |
| 2 | Continuous meadow colour and fine roughness variation |
| 3 | Weathered stone with pits and moss |
| 4 | Timber grain |
| 5 | Subtle ceramic texture |
| 6 | Water-filled acrylic with a refractive index of 1.335 |
| 7 | Thin architectural glazing that passes straight rays |

Profiles 3â€“5 use metre-scale coordinates and material repeat. For 6 and 7 give the material a nonzero `clear` and an appropriate roughness. The fallback renderer approximates refraction. Keep a separate baseline for that rendering path.

## Set material scale and texture maps

A recipe can use the following material in its materials dictionary. Set an object's material field to paving. Place the source PNGs in the project first. Each path is relative to the project root.

```json
{
  "paving": {
    "surface": "stone",
    "color": "ffffff",
    "tile_m": [1.2, 0.6],
    "maps": {
      "albedo": "textures/paving.png",
      "normal": "textures/paving-normal.png",
      "orm": "textures/paving-orm.png"
    },
    "roughness": 1,
    "metallic": 0
  }
}
```

- Use non-interlaced 8-bit RGB or RGBA PNGs up to 4096 pixels per side and 80 MiB per file. Each map is optional. Albedo is sRGB. Normal is a glTF tangent-space map. ORM is linear with ambient occlusion in red, roughness in green and metalness in blue. Roughness and metallic multiply their respective channels. With ORM both factors default to 1. Otherwise they default to 0.55 and 0. Albedo defaults to white tint. Recipe-specific palettes, glass and trim can still tint the result.
- Set tile_m to the width and height of one complete texture repeat in metres. Both default to 1. Cylindrical walls use arc length and put the seam opposite the local front. Other faces use local planar coordinates. Curves, tapers and swept tubes may show seams. Scaling an entity after generation also scales the pattern. The generator exports UVs when maps are present.
- Objects can override preset fields. An object maps dictionary replaces the entire inherited dictionary. Use an empty dictionary to remove all maps. Check the JSON plan for resolved dimensions, hashes, factors and tile size. Missing or invalid maps stop generation. Changes to PNG content produce new versioned GLBs even if paths stay the same.
- The generated GLB embeds the input maps. Keep the original PNGs for regeneration. To exclude older generated versions when shipping, use ship.json as described below. Include all models loaded dynamically.

## Check placement before publishing

Add optional materials and checks to version 1 of environment.json. This complete example places a small object on a round pedestal. Run the plan without --apply first.

```json
{
  "version": 1,
  "materials": {
    "oak": {"surface": "timber", "color": "ca9159", "roughness": 0.45}
  },
  "objects": [
    {"id":"cup","kind":"profile","material":"oak","position":[0,1,0],"rings":[[0,0],[0,0.1],[0.2,0.1],[0.2,0]]},
    {"id":"base","kind":"profile","rings":[[0,1],[1,1],[1,0]]}
  ],
  "checks": [
    {"kind":"support","id":"base","target":0},
    {"kind":"support","id":"cup","target":"base","points":[[0,0,0],[0.08,0,0],[-0.08,0,0]],"max_slope_deg":5},
    {"kind":"clearance","id":"cup","target":"base","clearance_m":0}
  ]
}
```

- An object inherits color, roughness and surface from its material. Explicit local values win. Palette and trim properties remain independent. Changing the material updates only dependent objects.
- Support checks cast a vertical line at each local XYZ anchor after translation and yaw. The default is the origin in XZ at the mesh minimum Y. For overhangs and hollow shapes, specify the actual feet. Up to 64 points per rule are supported. A numeric target is a world Y plane. A named target uses the highest hit on that generated mesh, including either triangle winding. For multiple decks, identify the intended support as a separate object.
- Each hit returns height, upward normal, slope, signed distance, delta_y_m and suggested_origin_y_m. Positive delta means move up. If anchors disagree, inspect the support or orientation before editing. No automatic repositioning occurs. A missed surface has no suggested height. Indices start at zero.
- Clearance checks use world axis-aligned bounding boxes. Negative distance is penetration along the shortest separation axis. This conservative proxy can flag disjoint curved or rotated meshes. Only declared pairs are checked. Omit intentionally overlapping pairs.
- Both rules use metres. Default clearance is zero and default tolerance is 0.001. Support requires the specified gap within tolerance. Clearance specifies a minimum gap. A failed check returns JSON on stderr with exit code 1. Proposed writes remain visible but publication is blocked. Correct the source and rerun. These checks cover generated recipe geometry before any manual runtime overrides. They do not sample live terrain or physics.
- Profiles with zero-radius ends now generate closed triangle fans. Regeneration can produce a new asset hash for those profiles. Inspect the dry run before applying.

## Define the review before tuning

Save an ordered array in `views.json`. A view without a camera uses the active eye. Without the file, the view is named `default` at tick 1. One second is 60 ticks.

```json
[
  {"name":"arrival","tick":116,"size":"840x840"},
  {"name":"detail","tick":386,"camera":"eye","size":"960x640","set":["sunlight.light.power=80"],"settle":0}
]
```

```powershell
aero review garden --list
aero review garden arrival --repeat=3 --max-mae=0.1 --max-peak=32 --json
aero review garden arrival detail --json
aero review garden arrival --fallback --size=640x640
aero preview garden 116 840x840 --json
```

`review` uses one private player. Each view restarts from the project, advances to its tick, applies its assignments, then advances by `settle`. With edits the default is one extra tick. Set zero to inspect an immediate property change. Read the returned paths, actual tick, GPU, errors, warnings, timings and shader digest. For a stability check, use --repeat=2 through --repeat=32. Each subsequent capture is compared against the first at full resolution. Mean absolute error averages RGB channel differences on a 0 to 255 scale. Peak measures the worst channel anywhere. The difference PNG exaggerates errors fivefold. The example limits are illustrative. Set limits for your project or omit them to measure first. A breached limit returns a failing exit status. Inspect the report and peak location before changing any assets. This checks the same instant repeatedly. Use separate ticks for motion tests.

Each review has a unique folder below `.aero/reviews`. A review can run alongside a normal interactive player. Concurrent launches on one project are serialized by a lock. Retry if another review is busy. For an unsaved interactive edit use `shot 720x720 json=true` in that player.

## Iterate on one paused frame

Run `aero studio garden --size=512x512`. Wait for the JSON readiness line, then send one request per line. Keep the process open for more changes.

```json
{"view":"arrival"}
{"view":"arrival","hold":true,"set":["sunlight.light.power=75"]}
{"view":"arrival","hold":true,"set":["sunlight.light.power=95"]}
{"view":"arrival"}
```

`hold` retains earlier changes and skips the seek. It requires the same loaded view. The final request above reloads the view from the project. When a shot fails, check the error and `last_good`, fix the input and request the view again without hold. The player checks shaders before each shot. Enter `close` or close stdin to exit. A session log is in `studio.jsonl`. Editing a script requires rebuilding the player module through a new session.

## Validate an edit before recording

```powershell
aero do garden -- "open; schema light; close"
aero do garden -- "open; schema entity tower; close"
aero preflight garden -- "set tower.model.profile=5; step 2t; film 4.5s 720x720 format=mp4 fps=24"
```

Preflight runs supported scene edits and steps in a private instance. It checks capture arguments without recording. It returns one-based indices for completed, validated, failed and skipped commands. A validated film does not advance the clock or guarantee encoder or disk availability. The ordinary `restart` retains unkept edits. `restart fresh` drops the requesting author's unkept edits. `keep` writes edits to the project.

## Manage shaders

`aero shader-info garden` lists the resolved directory, engine digest, selected digest, overrides and include graph. `aero shader-info garden --init` creates `shader-overrides/base.json`. Copy only the files you need to change into the matching relative paths under `shader-overrides`. Include paths start at the shader root. Resolved files in `.aero/shader-sets` are generated and should be left alone. A changed base is reported before rendering. Review engine differences before updating the pin. An existing complete `shaders` directory can also be used. Choose one approach per game.

## Record and compare

```powershell
aero do garden -- "open; pace step; restart; film 18s 720x720 format=mp4 fps=24; close"
aero compare original.mp4 movie.mp4 comparison --cuts=4.5,9,13.5
```

An MP4 goes straight to FFmpeg with no audio. Supply an even width and height and set `AERO_FFMPEG` if needed. PNG is the default format. Set `AERO_CAPTURE_DIR` to a writable absolute folder on a suitable drive. Every take has a manifest. To stop early, create a file named `cancel` in the take. Check `status` and `written` before using a take. An interrupted MP4 may have no playable movie.

The optional comparison tool needs NumPy, OpenCV, FFmpeg and FFprobe. Use clips up to 90 seconds and a new destination directory. The source is on the left. It compares at presentation times, checks for cuts around supplied times, and writes a contact sheet, a silent paired video, a CSV and a JSON report with links to frame pairs. `--lagoon` enables the four-scene timings and the two specific colour masks for Lagoon. Visually check every missed or ambiguous detection. Those masks are unsuitable for other scenes.

## Measure frame times

```powershell
aero benchmark garden --seconds=60 --size=840x840
aero benchmark garden --seconds=60 --size=840x840 --fallback
```

This starts a separate player with its own state directory. It runs the live simulation at its normal speed, warms up for three seconds and samples every frame for 1 to 600 seconds. The JSON report includes the GPU, renderer capabilities, shader digest, median, p95 and p99 frame intervals, GPU times and average pass costs. The trace contains elapsed time, world tick, wait time, visible scene counts and GPU timings from the last completed command buffer. Times are in milliseconds except where marked. Missing timer results are null. Check that ticks advance and compare equivalent hardware and settings.

A packaged game also accepts `--benchmark 60 --size 840x840` and prints the report path to stderr. For fallback add `--no-rays --no-mesh`. Runs are offscreen at a fixed internal scale with sound muted. They exclude window presentation and display synchronization. Check interactive playback separately.

## Ship a project

`aero ship garden garden-finished` stages and tests its result. A game can limit source models with `ship.json` such as `{"version":1,"models":["trees/oak.glb"]}`. Include assets referenced by scripts. Active generated GLBs are added automatically to this allowlist. Projects without an allowlist include all their model files. `build.json` records the selected models, byte sizes, exclusions and shader digest. Distribute the complete finished folder including libraries, motions, licenses and shaders.

## Check disk usage

`aero storage garden` is a dry run. It reports logical and allocated bytes by category and lists old generated meshes whose names still match their content hashes. It leaves takes, source files, arbitrary models and development caches alone. A `.pin` file in `generated` protects the whole folder. A sibling named `asset.glb.pin` protects one asset. Check references created dynamically in scripts before moving candidates. After closing players, `aero storage garden --quarantine` moves unused generated meshes into a separate recovery directory and reports its path. Moving files on the same drive does not free disk space.
