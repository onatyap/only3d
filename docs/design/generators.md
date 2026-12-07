# Generators: endpoints to open-source tools (draft plan)

Status: plan agreed 2026-12-06; nothing is built. This note backs the "Endpoints to open-source
generators" idea in `docs/roadmap.md`. The benchmark is desk research from each project's README,
GitHub's search and a few comparison articles. No tool was run, so print quality is what the
authors claim. Star counts are from 2026-12-06.

## The idea

Open-source programs make things to print: maps, vases, lamps, keychains, bins. only3d gives
people an easy way to work with them and print what they make. They add almost nothing to
only3d's size: a tool is fetched on first use, never bundled, and stays a separate program.

## How a tool is connected

One small manifest per tool: its name, its parameters, how to run it and what file it gives
back. The result comes in through the import path only3d already has, as an `import` node with
its variables, so the parameters show as sliders in the Parameters panel and can be re-run, the
way `.scad` variables do today. A `generate`-style tool makes it one call for the GUI, the CLI
and MCP alike.

"How to run it" is one of these kinds, in the order to build them (a fourth, a model behind
the user's own API key or model server, is described under Busts):

1. **A script or command.** only3d runs it as an external program, as it runs OpenSCAD.
   OpenSCAD customizer files work today; CadQuery and build123d scripts are next. This is the
   largest pool and the easiest for an agent to drive.
2. **A page in the browser.** The tool opens in the user's browser with the location or settings
   prefilled where it has share links. The user then brings the file they download in
   themselves: by dragging it into only3d, with Import, or by giving its path to an agent
   (`import_file`). only3d does not watch any folder. Works with every web tool, with no change
   on their side.
3. **A local copy of a web tool.** only3d fetches the tool's static build at a pinned version,
   serves it from its own process and adds a "Send to only3d" button that hands the export to
   the import path. For agents, only3d drives that same page in the Chrome or Edge already
   installed, headless.

Looked at and set aside:
- **An embedded web view.** The GUI is egui, which has none; adding one per OS costs the most in
  size and upkeep, and agents still couldn't drive it.
- **An `only3d://` link** can't carry the file: these tools build the model inside the browser,
  so there is no URL to fetch.
- **A "send to only3d" hook upstream** depends on every maintainer, and a hosted page posting to
  a local app meets browser permission prompts. Nice to have later.
- **Running a web tool's code in Node** needs custom work per tool; few expose a library.

## What the manifest must handle

- Numbers, toggles and choices as parameters (sliders in the Parameters panel).
- **A picture as input** (keychains).
- **Several files or colours as output**: a lamp is several parts; a keychain is one body per
  colour, which maps onto an object's parts with their own filaments.
- Steps after generating, done by only3d's own tools: repair, set a real size, a flat base, a
  keyring hole.
- A pinned version, and the user's approval when a tool is added: it runs someone else's code.

The agent flow stays: add the tool, generate, printability check, ask the user, print.

## The "only3d extension", in three steps

1. **Manifests are internal first.** We write one per tool and keep them in this repo. Authors
   do nothing.
2. **Existing conventions work with no manifest:** OpenSCAD customizer files today, CadQuery and
   build123d scripts next.
3. **Publish the format later**, once about ten tools work and it has stopped changing: a file
   authors add to their own repo, and an "add from a repo link" command.

Why not publish a spec first: authors won't adopt one from a young app, tools change and break,
and a published format is hard to change.

Prior art: Thingiverse Customizer and OpenSCAD's customizer (parameters described in comments,
which only3d reads); MakerWorld's Parametric Model Maker (OpenSCAD in the browser, closed to
that platform); [PartCAD](https://github.com/partcad/partcad) (a manifest per repo for parts);
MCP servers for CAD such as [Kiln](https://github.com/codeofaxel/Kiln) and
[build123d-mcp](https://github.com/pzfreo/build123d-mcp) (agents only, no window or print
step). None combines parameters, a way to run the tool and a print step.

Licences: GPL and AGPL tools are fine to run as separate programs. Check each one before
redistributing it from a registry of ours.

## Benchmark

"Headless" says whether an agent can run it without a person at the page.

### The most-starred repos

The stars are in engines, libraries and ML models. Vase, lamp and keychain apps have no large
repos (the biggest found has 11 stars); those generators mostly live as OpenSCAD customizer
files on MakerWorld and Thingiverse.

| Area | Repo | Stars | Licence | Headless |
|---|---|---|---|---|
| Engine | [OpenSCAD](https://github.com/openscad/openscad) | 10.8k | GPL | Already used by only3d, with live variables |
| Engine | [CadQuery](https://github.com/CadQuery/cadquery) | 6.2k | Apache | Good: Python scripts, STEP and STL out |
| Engine | [build123d](https://github.com/gumyr/build123d) | 4.0k | Apache | Good: Python scripts |
| Library | [BOSL2](https://github.com/BelfrySCAD/BOSL2) | 2.5k | BSD | Good, through OpenSCAD |
| Gridfinity | [gridfinity-rebuilt-openscad](https://github.com/kennetek/gridfinity-rebuilt-openscad) | 2.3k | see repo | Good, through OpenSCAD |
| Gridfinity | [gridfinity_extended_openscad](https://github.com/ostat/gridfinity_extended_openscad) | 952 | GPL-3.0 | Good, through OpenSCAD |
| Gridfinity | [tracefinity](https://github.com/tracefinity/tracefinity) | 800 | MIT | Unknown; bins from photos of tools |
| Boxes | [boxes.py](https://github.com/florianfesti/boxes) | 1.3k | GPL-3.0 | Good: Python command line; aimed at laser cutting |
| Enclosures | [YAPP_Box](https://github.com/mrWheel/YAPP_Box) | 538 | MIT | Good, through OpenSCAD |
| Gears | [chrisspen/gears](https://github.com/chrisspen/gears) | 414 | see repo | Good, through OpenSCAD |
| Maps | [map3d](https://github.com/cartesiancs/map3d) | 2.7k | MIT | Browser only; GLB out |
| Terrain | [TouchTerrain](https://github.com/ChHarding/TouchTerrain_for_CAGEO) | 312 | see repo | Good: Python, STL out |
| Picture to print | [Kromacut](https://github.com/vycdev/Kromacut) | 345 | AGPL-3.0 | Browser and desktop only |
| Image to 3D | [Hunyuan3D-2](https://github.com/Tencent-Hunyuan/Hunyuan3D-2) | 15.7k | Tencent | Python; needs a GPU |
| Image to 3D | [TRELLIS](https://github.com/microsoft/TRELLIS), [TRELLIS.2](https://github.com/microsoft/TRELLIS.2) | 14.5k, 13.5k | MIT | Python; needs a GPU |
| Image to 3D | [TripoSR](https://github.com/VAST-AI-Research/TripoSR) | 7.6k | MIT | Python; smallest GPU need |
| Image to 3D | [modly](https://github.com/lightningpixel/modly) | 8.9k | MIT | Desktop app for local models; not read |
| Photos to 3D | [Meshroom](https://github.com/alicevision/Meshroom) | 13.1k | see repo | Has a command line; needs many photos |

### Maps

| Tool | Runs as | Licence | Output | Notes |
|---|---|---|---|---|
| [map2stl](https://github.com/albertomors/map2stl) | Static browser app | MIT | STL, coloured 3MF, GLB | Links keep the view; split pieces for large prints |
| [Your Place (3d-city)](https://github.com/yourplace3d/3d-city) | Static browser app | MIT | Watertight STL | Share link holds coordinates; has a headless-browser test |
| [map3d](https://github.com/cartesiancs/map3d) | Browser | MIT | GLB only | Needs a GLB importer |
| [osm-to-3dprint](https://github.com/nimbus-flight/osm-to-3dprint) | Python | MIT | STL | Not read in detail |
| [mapto3d](https://github.com/shantanugoel/mapto3d) | Rust | MIT | STL | Not read in detail |

Covered by kinds 2 and 3; the two command-line tools may fit kind 1.

### Vases (sliders and toggles)

| Tool | Runs as | Licence | Output | Headless | Print notes |
|---|---|---|---|---|---|
| [Lathe](https://github.com/jfromaniello/lathe) | Browser, plus a script that exports STL from a JSON of parameters | MIT | Watertight STL | Yes; the design lives in the URL | Solid for vase mode, or a shell. Deep ribs with strong twist can self-intersect, unchecked |
| [VaseMaker](https://github.com/dcityorg/vasemaker) | Browser only | MIT | Watertight STL, JSON design | By driving the page | 29 shapes, 13 textures, cutouts |
| [LuminaForge](https://github.com/potalora/luminaforge) | Browser only, not hosted | MIT | STL | By driving the page | Two styles; its lamp side isn't built |
| [VaseDjinn](https://github.com/JGPare/vaseDjinn) | Flask server in Docker | none stated | STL | No | Poor fit |
| [isosurface-vase](https://github.com/JEHoctor/isosurface-vase) | Python script | none stated | STL | Yes, but the design is hard-coded | A demo |

Covered.

### Lamps (sliders and toggles)

| Tool | Runs as | Licence | Output | Headless | Print notes |
|---|---|---|---|---|---|
| [openlamp](https://github.com/jahoefne/openlamp) | Static browser app, plus a command line | MIT | One STL per part, ZIP, `.lamp.json` | Yes | E27 and E14 holders, a "fit test only" export, no supports up to 45°, 0.8 mm walls for glow |
| [Lathe](https://github.com/jfromaniello/lathe) | As above | MIT | STL | Yes | Has a lamp-socket hole |
| [Voronoi lamp generator](https://github.com/hermes98761234/voronoi-lamp-generator) | Static browser app | MIT | Watertight STL, SVG | By driving the page | Walls under 1.2 mm are fragile; very young |
| [Lampshade Studio](https://github.com/kanishksingh3012/lampshade-studio) | Browser | not read | STL, 3MF (its description) | Unknown | Page could not be read |

Covered, once a generator can return several parts. Socket fit suits `fit` calibration. None
addresses heat from the bulb, so only3d says "LED only" itself.

### Keychains (from pictures)

| Tool | Runs as | Licence | Output | Headless | Print notes |
|---|---|---|---|---|---|
| [ColorPlate](https://pypi.org/project/colorplate/) | Command line and a local browser GUI (Python) | MIT | One watertight STL per colour, plus a colour manifest | Yes | SVG or PNG in. Warns on features thinner than the nozzle. No keyring hole |
| [keychain-maker](https://github.com/andzhik/keychain-maker) | Static browser app | none stated | Multi-colour 3MF | By driving the page | SVG, PNG, JPEG, WebP in. Has a keyring hole |
| [Kromacut](https://github.com/vycdev/Kromacut) | Browser and desktop app | AGPL-3.0 | STL, 3MF with one object per colour | By driving the page | Photo-style colour layering; gives the swap layers |
| [Lumina Studio](https://github.com/lumina-layer-studio/Lumina-Layers) | Python server with a browser front end | AGPL-3.0; attribution on shared output | 3MF | Not documented | Loops, outlines, magnet cavities. Needs a printed colour calibration first |

Covered, once a generator can take a picture and return a body per colour. Blocked on our side
for printing: a filament change mid-print hung the H2D (F-20).

### Busts (from pictures): through an extension

Decided 2026-12-06: only3d does not build or host an image-to-3D model. Busts come in through
an extension that connects to the user's own API account or their own local model server.

| Model | Licence | Needs | Output | Print notes |
|---|---|---|---|---|
| TRELLIS.2 | MIT (two render libraries have their own terms) | NVIDIA GPU, 24 GB | GLB | Best detail; meshes can have holes and need repair |
| Hunyuan3D 2.1 | Tencent community licence; not usable in the EU, UK or South Korea | 10 GB for shape, 29 GB with texture | GLB, OBJ | Described as holeless; about 2 minutes |
| TripoSR | MIT | About 6 GB; slow CPU fallback | OBJ, GLB | Fast; weakest on organic shapes |
| Stable Fast 3D | Stability community licence (free under $1M revenue) | About 6 GB | Textured mesh | Low polygon count |

What the extension needs:
- A fourth kind of "how to run it": a model reached with the user's own API key (about $0.07 to
  $0.50 per generation, paid by the user to the provider), or a model server the user runs,
  which is realistic only with a recent NVIDIA card. only3d ships no model and no key.
- Consent before each upload: a photo of a person leaves the machine.
- Repair, a real size and a flat base before the printability check; hollowing an arbitrary mesh
  isn't built.
- Honest expectations: none of the sources assess faces, and one photo means the model guesses
  the back of the head.

## To check before building

- Each tool's licence, and that it really runs headless.
- That web tools work from a local address (they fetch map data from public servers), and how
  stable their export buttons are for the headless path.
- A GLB importer, for tools that export nothing else.
