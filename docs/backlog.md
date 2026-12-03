# only3d backlog

This backlog combines two sources:

1. The frictions you found using only3d (F-*).
2. The 80/20 capabilities from the 2026-11-15 benchmark (C-*). That benchmark covered:
   - slicers and printer apps: Bambu Studio, OrcaSlicer, PrusaSlicer, Cura, Handy, OctoPrint, bambuddy, Spoolman;
   - modelling tools: Fusion, Onshape, Shapr3D, Plasticity, OpenSCAD, build123d, Tinkercad;
   - AI and agent CAD tools;
   - your own print projects.

Priorities and phases are in docs/roadmap.md. ✅ marks items that are done.

**Type:** **bug** = something is broken · **ux** = it works but feels wrong ·
**feature** = something new.
**Size** is a rough guess: S under a day, M a few days, L a week or more.

## Your frictions

### Activity panel

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-01 | ux | ✅ Remove the "you + agents · live" header | A label only. Remove it; who did what stays visible in each row. | S |
| F-02 | feature | ✅ Rows should respond to hover and click (revised 2026-11-15: a click opens copyable text, right-click copies, selection only on request) | Hover highlights the row and the object it touched. Click selects that object, or opens the step's details (what changed, which revision); an "undo to here" could follow. | S–M |

### Objects panel

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-03 | feature | No plates: you cannot add plates | The project has a single plate today. Add plates as a first-class layer: add, rename, reorder and duplicate plates; move objects between them; slice and print a plate, or all plates in turn. Bambu 3MF plates already import and should map onto this. Ties to C-8 (batch and queue). | L |
| F-04 | ux | A more structured, thorough object panel | A tree: plate → objects → parts/modifiers. Each row shows filament colour, visibility, lock, size and copies, with search and filters. Right-click opens the actions (duplicate, arrange, split, set filament). Design together. | M |

### Inspector and selection

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-05 | feature | Better move/rotate/scale that feels native to 3D designers, with PowerPoint-like comfort. **Agreed:** the anchor is the last-picked object (one object → the plate); smart guides on by default; rotation snaps to 15° (configurable), plus "rotate so this face points…". Spec: docs/design/transforms.md | Two layers. (1) Viewport gizmos with snapping to grid, face and edge, numeric entry while dragging, and local/global axes, like Fusion, Shapr3D and Blender. (2) Panel buttons for exact values. Discuss: which tools you use daily. | L |
| F-06 | feature | Efficient Elements-style alignment and sizing. The full Efficient Elements → 3D mapping is in docs/design/transforms.md, waiting for your validation | Align and distribute against a **last-picked anchor**; match size and position; nudge by set steps; place on face, centre on plate, drop to plate. Review Efficient Elements' full set together. | M |
| F-07 | feature | More shapes | Today: box, cylinder, sphere, torus, extrude, revolve, import, booleans, hull, arrays. Candidates: rounded slot, tube, wedge or prism, polygon, cone/frustum, text, thread, screw hole and insert, plus 2D sketch → extrude with fillets on chosen edges. Overlaps with C-2. Discuss which come first. | M–L |

### First run

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-16 | feature | On first launch, pick the app you know best (only3d, Bambu Studio, Fusion, Blender…, or Advanced) and get its layout, keyboard, mouse navigation and gizmo style | The spec is in docs/design/transforms.md. The only3d and Bambu keymaps and the dock layouts already exist. Each profile is one keymap, one navigation map, one gizmo style and one layout. | M–L |

**Principle (agreed 2026-11-15):** everything is transparent and configurable. Defaults are
visible, every one can be changed, they are stored in readable files, and agents can read and
change them too.

### Spools

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-08 | ux | A better spool registration panel | Proposed flow: pick the material and brand from presets, the colour from a swatch or the AMS, net weight, and the empty-spool weight, then weigh to set what's left. RFID spools register themselves. Show every spool as a card with the amount left, where it is and when it was last used. | M |
| F-19 | ux | Spool location: a dropdown plus a custom/new entry | The AMS slots, external holders and places already used, plus "New location…". Phase 3, with F-08. | S |
| F-09 | bug/ux | ✅ `multi_filament_unsupported` error when slicing. Now "Open in Bambu Studio" | **By design**: the native slicer prints one filament per plate. The real problem is the dead end. Proposal: Slice falls back to Bambu Studio's slicer for multi-filament plates (`export_bambu_project`, which already works) and says so. Native multi-colour stays deferred; see "Not doing now". | S–M |

### Plate

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-10 | ux | ✅ Show which way the plate faces, like Bambu's text on the plate (thin, grid-coloured lines) | Print FRONT and BACK (and the H2D's nozzle zones, already drawn) on the plate in the viewport. | S |

### Projects

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-11 | feature | A workspace panel like VS Code's explorer, on the left by default | A folder tree of the project workspace: project files, imported STL/3MF/STEP, presets, exports and print history. Open, drag onto the plate, rename, reveal in Finder. Pairs with F-03 (plates) and the print history. | M–L |
| F-12 | bug | ✅ Importing a Bambu project while an object is on the plate made all the imported objects one colour | **Reproduced 2026-11-15** with `3_flowers_x4_white_pink.3mf`, and it happens on an empty plate too. Each flower is one object with white and pink parts; only3d keeps one filament per object, so the pink parts take the white. The import did say so, but the window never showed the note, and the note wrongly said `export_bambu_project` keeps the colours. Phase 0: an amber warning in the window and a true message. Real fix: parts with their own filament, in F-04. | S |

### UI

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-17 | feature | Show the built-in camera's location (a vertical line, toggleable) | Helps place objects where the camera sees them. Measure the H2D camera's position on the printer rather than guessing it. Phase 1. | S |
| F-18 | feature | Right-click menus on objects, plates and empty areas | Context menus on objects (viewport and tree), plates, parts, empty plate and viewport space. Entries are the existing tools, with shortcuts. The activity rows already have one (copy). Phase 1. | M |
| F-13 | ux | Better-looking sliders | Design together. Options: a thin track with a value bubble, a click-to-type field, and marks at preset values. | S–M |
| F-14 | ux | ✅ "Slice plate" is in an unintuitive place. Now one button, bottom right of the view | It appears in both the Print panel and the top bar. Proposal: one primary action at the bottom right of the viewport that follows the flow: Slice → Print… → Printing 42%. Discuss. | S |
| F-15 | bug | ✅ The Preferences UI-scale slider fights itself | **Cause found.** The scale is applied on every drag step, so the whole UI rescales under the pointer and the slider jumps to another value. Fix: apply on release, or use −/+ steps (⌘+ and ⌘− already work). | S |

### Agent use on a real project (2026-11-24)

Reported by an agent driving only3d over MCP on a two-plate project (an imported lamp shade STL
with per-object overrides, and a floor disc with its own spool on plate 2). Not yet reproduced
here.

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-45 | bug/ux | `update_object` `settings` rejects Bambu's key names, one key per call | Six settings took four calls, each failing on the next unknown key (`bottom_shell_layers` → `bottom_layers`, `brim_type` → `brim_width`, `seam_position` → `seam`, then a bad value). Proposal: report every unknown key in one error, and accept Bambu's names as aliases (`top_shell_layers`, `bottom_shell_layers`, `seam_position`, `brim_type`, `sparse_infill_density`…), since agents and slice scripts use them | S–M |
| F-46 | ux | `seam` takes only `rear` or `nearest` | Bambu calls it `back`, so `back` failed with "unknown variant". Proposal: accept `back` for `rear`; consider `aligned` and `random` | S |
| F-47 | ux | No `brim_type` | "No brim" has to be written as `brim_width: 0`. Proposal: map `brim_type: no_brim` to width 0 (and `auto` / `outer_only` if supported) | S |
| F-48 | ux | Slice results number filaments by plate, not by project slot | Plate 2's object uses project slot 2 (PETG Gray) and `plates` shows `[2]`, but `slice` returned `filaments: [{slot: 1, …}]`, which reads as slot 1 (PETG White). Proposal: report the project slot and the preset or spool | S |
| F-49 | ux | Per-object overrides are listed as warnings | "object 'shade_A' overrides: …" comes back under `warnings`, although it is wanted. Proposal: a separate `overrides` (or `notes`) field, so real warnings stand out | S |
| F-50 | bug | `session {open: true}` says no window was open when one was | With another window open, it answered "No only3d window was open, so one was opened". The new window was right; the text is wrong | S |
| F-51 | feature | Toolpath render shows every layer up to N | `render` with `toolpaths` and `layer: N` stacks all layers below, so from the top one layer can't be inspected (relief pockets, the seam at mid-height). Proposal: a single layer or a layer range | S–M |
| F-52 | feature | No way to see where the seam lands | Checking that `seam: rear` put the outer-wall starts in a 1.2 mm groove at +Y meant parsing G-code by hand. Proposal: `slice` or `check` reports seam positions (angle or x, y per layer, or a summary) | M |
| F-53 | ux | Duplicating a plate gives copies ids that differ only in case | `plate {action: duplicate}` copied `shade_A` as `shade_a`: easy to mix up for agents, and for file names on a case-insensitive disk. Settings and overrides were copied correctly. Proposal: suffix copies (`shade_A_2`) or ask for an id | S |

### Agent use on a real project (2026-12-03)

Reported by an agent printing a lantern over MCP.

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-54 | bug | ✅ The lantern's slice claimed gyroid infill and Arachne walls; only3d printed neither | The process preset asked for both; only3d silently printed grid and classic walls and copied the preset's values into the G-code config. Fixed 2026-12-03: gyroid infill and Arachne walls are native (checked against Bambu Studio 2.09: gyroid 6.83 g vs 6.90 g, Arachne 1.97 g vs 1.99 g); patterns still missing (cubic, lightning…) warn and the config names what was printed | M–L |
| F-55 | bug | ✅ The user approved plate 2, then the printer refused the start | The printer was in cloud mode (or Developer Mode off), so it refuses unsigned commands and raises `0500_0500_0001_0007`, which had no text. Fixed 2026-12-03: the code has its text; while it shows, the preflight fails before approval; a refused or unanswered start returns `printer_auth_required`, records no print; the print dialog offers Open in Bambu Studio (only3d's slice) and per-model LAN Only + Developer Mode steps with a check (`printer_lan_mode`, docs/lan-only.md). Still open: knowing the mode before the very first start (SSDP's `DevConnect`, slow and blocked while Bambu Studio holds the port), and checking the menu paths on models other than the H2D | S–M |

## The 80/20 capabilities (benchmark)

| ID | Capability | Status today | Related frictions |
|---|---|---|---|
| C-1 | Cloud-free H2D link done right: send, monitor, camera, alerts, AMS mapping checked after sending, phone notifications, one-click reprint | Mostly done and verified on the H2D. Missing: notifications, the AMS check after sending, reprint | — |
| C-2 | Modelling core for functional parts: fillet/chamfer on chosen edges, shell, 2D profiles with offset, holes (clearance, countersink, insert, teardrop), text, mirror, split | Partial | F-05, F-06, F-07 |
| C-3 | Fit calibration from real prints: clearances per printer and filament, learned from test coupons and fed into holes and params. *No product does this.* | Missing | — |
| C-4 | Spec as tests: checks saved with the project (dimensions, interference, clearance, overhang), run after every change | Partial: the tools exist but checks are not saved per project | — |
| C-5 | Trustworthy time and grams, and slicing on a par with Bambu: overhang slowdown, elephant-foot compensation, monotonic surfaces, seams | Partial: start G-code and config identical to Bambu's; estimates −14…+40% | F-09 |
| C-6 | Filament calibration stored with the filament: flow, pressure advance, max volumetric speed | Missing | F-08 |
| C-7 | Bring in and adapt existing models: repair, cut/split, hollow, add holes, hooks and text to imported STL/3MF | Partial | F-12 |
| C-8 | Batch and queue: several plates, copies, scheduled start | Missing | F-03 |

**Foundation, done:** the agent layer.
- MCP, with approvals in the window.
- Events (`wait_for_event`) and resources.
- Prompts and the skill.
- The eval harness (5/5 tasks pass).

**Cheap, agent-native wins:**
- Explaining settings: Cura's #1 plugin is a settings guide.
- Choosing orientation for function (where the hole points, which way the load runs), not just overhang.

## Known gaps and debts from the build so far

- ~~Nothing is committed to git yet.~~ Committed and tagged `baseline` (2026-11-15).
- **Printer actions not yet tried on the H2D:**
  - an approved print started by an agent;
  - AMS load/unload with the corrected commands;
  - answering a real alert (resume/ignore/stop).
- **MCP extras missing:** push notifications for resource changes, and progress notifications during long tools.
- **Slicing quality backlog** (docs/upstream.md): overhang slowdown, elephant foot, look-ahead time estimates, monotonic surfaces, seams, gap fill, bridges.
- **bambuddy commands still to adopt:** pressure-advance management, the calibration bitmask, print options.
- ~~AMS drying on a real AMS 2 Pro~~: checked on the H2D's AMS 2 Pro (2026-11-21). `dry` (PLA, 45 °C, 1 h, approved in the terminal) was accepted, went `checking` → `drying` (heating) with the job as sent, and `stop_drying` returned it to `off` with no alerts. Not yet tried: an AMS HT, `rotate_spools`, and drying during a print.
- ~~Leftover records~~: the six diagnostic records were deleted with `print_delete` (2026-11-15).

## Not doing now, and why

- **Native multi-colour slicing with flush minimisation.** Large; Bambu Studio handles these plates (F-09 makes that seamless).
- **Our own camera AI.** Users turn Bambu's off because of false stops; we relay the printer's own alerts instead.
- **AI image-to-3D.** MakerLab already does it, and the results are decorative, not functional.
- **Full assemblies and joints, laser and farm tools, exotic slicing, social feeds.**

## To discuss before prioritising

1. **F-05 / F-06:** which move/rotate/scale tools you use daily, and a walk through Efficient Elements' feature list together.
2. **F-07 / C-2:** which shapes and features come first.
3. **F-11:** what belongs in the workspace tree (just project files, or also presets, prints and spools).
4. **F-13 / F-14:** slider style and where the main action lives.
5. **F-12:** the Bambu project file you imported, to reproduce the bug.
