# only3d roadmap

Draft for agreement, 2026-11-15. It is built from `docs/backlog.md`, which holds the friction items
F-*, the benchmark capabilities C-* and the debts, and from `docs/design/transforms.md`.

## How it is ordered

1. **Fix daily friction first.** These items are cheap and you hit them every session.
2. **Build foundations that unlock many items:** plates, the object tree and the arrange system.
3. **Then the differentiators,** the things no benchmarked tool does well: fit calibration from
   real prints, project checks that run after every change, and modelling that gives a printable
   part in minutes.
4. **Agents keep parity throughout.** Every feature is a tool first, gets an eval task, and the
   GUI calls the same tool.

## Definition of done (every item)

- A tool for the feature exists in `tools.rs` / `printer.rs`. The GUI and agents both call it.
- Tests and clippy pass, and the GUI is checked with a screenshot.
- At least one eval task covers it, and the suite still passes.
- Anything that touches the printer is verified on the H2D, with your approval where it is gated.
- **Each phase ends with one of your real projects done in only3d**, start to finish.

## Phase 0: stabilise (about 1–2 days)

| Item | What | Size |
|---|---|---|
| Debt | **Commit everything to git** in a clean series of commits, and tag a baseline | S |
| F-15 | Fix the UI-scale slider fighting itself: apply on release | S |
| F-01 | Remove the "you + agents · live" header | S |
| F-02 | Activity rows: hover highlights the object, click selects it or shows the details | S–M |
| F-10 | FRONT and BACK printed on the plate | S |
| F-14 | One primary action at the bottom right of the viewport: Slice → Print… → progress | S |
| F-09 | Plates with several filaments fall back to Bambu Studio's slicer instead of failing | S–M |
| F-12 | Imported Bambu objects come in one colour. **Cause:** they are multi-part (white petals, pink parts) and only3d has no parts yet; the window hid the warning. Phase 0 shows the warning and corrects its text; parts themselves come with F-04 | S |
| Debt | Remove the six diagnostic "exported" print records (with your OK) | S |

**Done when:** none of the listed frictions reproduce, and the work is committed.

**Status, 2026-11-15: done.**
- Committed as `baseline`, then the Phase 0 commit on top.
- The UI scale applies when you let go.
- The activity header is gone. Rows highlight their objects on hover; a click selects the objects
  and opens the full result.
- FRONT and BACK are drawn on the plate.
- One main button at the bottom right: Slice plate → time and grams with Print… → printer
  progress.
- Plates with several filaments get "Open in Bambu Studio": the project is written next to
  yours and opened there, because Bambu Studio's command line can't slice them.
- The import shows an amber warning when colours are lost (real fix: parts, F-04).
- New `print_delete` tool; the six test records are deleted, and ids are never reused.

## Phase 1: plates, workspace, objects and arranging (about 3 weeks)

| Item | What | Size |
|---|---|---|
| F-03 | **Plates**: add, rename and duplicate plates; move objects between them; slice and print per plate or all in turn. Bambu 3MF plates map onto them | L |
| F-03 ✅ | Plates done 2026-11-15: `plates`/`plate` tools, the active plate scopes slice/check/print/arrange/render, Bambu 3MF plates import as plates and export to Bambu Studio as plates, plate tabs in the viewport (rename, duplicate, remove, move selection), eval `two_plates` passes | |
| F-11, F-04 ✅ | Workspace panel done 2026-11-15: PLATES (plates → objects with colour, size, hide, lock, filter, drag onto a plate, right-click), FOLDER (lazy tree of a chosen folder; open projects, import models, onto a new plate), PRINTS (history with the full trace). `workspace` tool, `locked`; evals `find_in_workspace` and `two_plates` pass. Parts done 2026-11-15: objects carry `parts` (own filament, move with the object, each checked on its own); multi-part Bambu 3MFs import with their parts (the orchids come in white with pink centres; modifiers no longer turn solid); renders, the viewport, 3MF export and the Bambu export keep the colours; MCP e2e + eval `two_colour_coaster` pass | |
| F-06 ✅ | Arrange done 2026-11-15: `arrange` ops align, dock, distribute/stack, grid, circle, swap, snap to cells, match_size (match/stretch/fill), copy_transform against the last-selected anchor or the plate; `duplicate_object` in a direction or a grid; Inspector Arrange section with 30 drawn buttons (⌥ = plate), each a bindable action (`arrange.*`); anchor outlined in the viewport; eval `arrange_pegs` passes | |
| F-05 ✅ | Gizmo done 2026-11-15: CAD triad by default (move arrows, rotate ring and box handles for width, depth and height on a selection; "One tool at a time" in Preferences), move snaps 1 mm (⌥ 0.1), rotation 15° (⌥ 1°), smart guides that snap to other objects' and the plate's edges and centres with gap labels (⌘ skips), values typed while dragging (Tab X/Y, Enter, Esc); all in Preferences / ui.json. Not yet: "rotate so this face points…" (lay flat exists) | |
| F-11 | **Workspace tree** like VS Code's explorer, on the left by default: projects and their plates, imported models, presets, exports and print history. Built together with plates, so plates live in it | M–L |
| F-04 | Object tree: plate → objects → **parts with their own filament** (so multi-colour Bambu objects keep their colours in the view, the export and the slice), with filament, visibility, lock, size and copies; search; right-click actions | M–L |
| F-05 | Gizmo: CAD triad + box handles, values typed while dragging, snapping (grid 1 / 0.1 mm, 15°, faces and edges), smart guides with distance labels, rotate so a face points a chosen way, lay on face | L |
| F-06 | Arrange, against the last-picked anchor (one object → the plate), all as shortcut-able tools: align, dock, distribute (equal or mm gap), stack, matrix, circular, duplicate in a direction, swap, match size, stretch, fill, smart resize, copy/paste transform, snap to plate-grid cells | L |
| F-13 ✅ | Sliders done 2026-11-15: thin track, round knob with a value bubble while dragging, a field to type the exact value, and a tick at the preset's own value (click it to go back) | |
| F-17 ✅ | Camera line done 2026-11-15: a camera toggle in the view strip draws a dashed vertical line at the position you enter in Preferences → Viewport (measured from the plate's front-left corner; not guessed) | |
| F-18 ✅ | Right-click menus done 2026-11-15: objects in the viewport (edit, hide, lock, lay flat, filament, arrange, move to plate, rename, settings, delete) and empty space (add here, import, paste, select all, arrange, add plate, view, slice); plate tabs, tree rows, parts, files, prints and activity rows have theirs; shortcuts shown | |

**Done when:** you lay out a real batch plate in only3d and print it, for example a set of
keychains or small tools, using plates and the arrange tools rather than typed coordinates.

**Status, 2026-11-15:** everything above is built and checked (tests, MCP end-to-end, screenshots;
the full agent eval suite passes 9/9, $2.33). What remains is the real-project print, which needs
you at the printer.

## Phase 2: functional parts, fast and right (about 2–3 weeks)

| Item | What | Size |
|---|---|---|
| C-2 / F-07 | Modelling core: fillet or chamfer on *chosen* edges, shell, 2D profiles with offset, a hole library (clearance, countersink, heat-set insert, teardrop for supportless printing), text, mirror, split, and the shapes picked from F-07 | L |
| C-4 | **Project checks**: checks saved with the project (dimensions, interference, clearance, overhang, wall thickness), run after every change and shown in the Checks panel. Your `check.sh` habit, built in | M |
| C-3 | **Fit calibration**: generate test coupons, record your caliper results per printer and filament, and feed the learned clearances into holes and parameters automatically | M |

**Done when:** a functional part (a hanger or a wall hook) is modelled, checked and
printed in only3d, and its fits come out right first time from your calibrated clearances.

**Status, 2026-11-15:** built and checked (unit tests, MCP end-to-end, screenshots, evals
`bracket_with_holes` and `calibrated_pin_hole` pass):
- **Shapes:** `slot`, `tube`, `polygon`, `wedge`, `text` (sans and mono, holes in letters kept),
  and `extrude` with `corner_radius`.
- **`shell`:** box, cylinder, slot, polygon and extrude; open or closed.
- **`hole`:** M2–M8 clearance, tap, countersink, counterbore, heat-set insert and nut trap, plus
  horizontal teardrops.
- **`split_object`** and `update_object {mirror}`.
- **Saved design checks** (`check {add}`): size, clearance, wall and overhang. They rerun on every
  change and show ✓/✗ in the Checks panel, which has an "add a check" form.
- **Fit calibration** (`fit`): a labelled coupon and pin; slip and press recorded per printer and
  filament; holes widen by the slip fit automatically. It's in the Spools panel too.

Not yet: fillets on chosen edges of arbitrary shapes (boxes and cylinders have them).
Remaining: a real functional part printed with your calibrated fit.

## Phase 3: print right the first time (about 2 weeks)

| Item | What | Size |
|---|---|---|
| C-5 | Trustworthy time and grams: include the H2D's start-sequence time and model acceleration properly; slicing quality items (overhang slowdown, elephant foot, monotonic surfaces, seams) | L |
| C-6 | Filament calibration stored with the filament: flow, pressure advance, max volumetric speed, tied to spools | M |
| F-08 | Spool registration panel: preset, colour from swatch or AMS, net weight, empty-spool weight, weigh, cards for each spool | M |
| F-19 | Spool location as a dropdown: the AMS slots, the external holders and every place you've used before, plus "New location…" for a custom one | S |
| C-1 | Finish the H2D link: phone notifications, AMS slot check after sending, one-click reprint | M |
| Debt | Verify on the H2D: an agent's approved print, AMS load/unload, answering a real alert | S |

**Done when:** only3d's time estimate is within about 5% of the real print on your next three
jobs, and a new filament can go from registered to calibrated to printing without leaving
only3d.

**Status, 2026-11-15:** built and checked (tests, MCP end-to-end, screenshots):
- **Spool panel:** material, preset, weights, location dropdown with "New location…", price; Move
  to and Calibration… on right-click.
- **Spool calibration:** flow, pressure advance and max volumetric speed, applied when slicing.
- **Learned print times:** the watcher records first layer, pauses and finish; slices say
  "on the printer ≈ …".
- **When a print ends:** a macOS notification, plus an optional ntfy URL for your phone.
- **Print again:** from Prints; it reopens the exact version printed, then the usual checklist.

Not built: overhang slowdown, elephant-foot compensation, monotonic surfaces and seams (slicing
quality), and an AMS slot check after sending.
Needs you: three real prints to train the times, and the H2D-verify list (an agent's approved
print, AMS load/unload, answering a real alert).

## Phase 4: batch, adapting models and onboarding (about 2 weeks)

| Item | What | Size |
|---|---|---|
| C-8 | Print queue and scheduled start, built on plates | M |
| C-7 | Bring in and adapt existing models: repair, split, hollow, add holes, hooks and text to STL/3MF | M–L |
| F-16 | First-run profile picker: only3d and Bambu Studio first, then Fusion, Blender, Onshape, Tinkercad, PrusaSlicer/Orca, and Advanced. Each sets keys, mouse navigation, gizmo and layout, with a summary before applying | M–L |

**Done when:** a new user picks "Bambu Studio" at first launch and feels at home. A MakerWorld
model gets adapted, for example scaled, hollowed with a hook added, then queued with other plates.

**Status, 2026-11-15:** built and checked (tests, MCP end-to-end, screenshots):
- **First-launch picker:** only3d, Bambu Studio, CAD, Blender or Tinkercad. It shows what it
  sets and saves the choice.
- **Print queue:** plates in order, a "next plate" notice when a print ends; you start each one.
- **Mesh repair** on import, and "Repair mesh" on right-click.
- **Adapting models** (holes, hooks, text, split) works through difference/union around the
  imported shape.

Not built:
- per-app mouse mappings (only the shortcuts and handle style change today);
- hollowing an arbitrary mesh (shell works on primitives);
- scheduled unattended starts. That one is deliberate: the H2D can't clear its own plate, and
  prints start only with you there.

## Feedback round after Phase 4 (built 2026-11-15)

From the user's test round:
- **Plates, Files and Prints are panels of their own.** Saved layouts gain Files and Prints once
  (`layout_version` in ui.json).
- **Arrange rows** are grouped by what they change: Align, Dock, Spread, Layout, Match,
  Stretch, Copy, Combine.
- **Duplicate moves nothing.** Copies go to the nearest free space beside the original. The
  Copies window (`arrange.copies`) does a count, a row, a grid (matrix) or fill the plate
  (`duplicate_object fill`).
- **Combine** (`combine` tool, right-click, Inspector row): assemble (each body keeps its
  filament), union, difference, intersection, and explode for an assembly. Everything stays
  where it was.
- **Spools on right-click:** the Filament menu lists the project's slots, then the spools on
  hand. Picking a spool adds or reuses its slot (`update_object spool`).
- **All plates at once:** the plates sit in a grid with the active one in focus and the others
  dimmed. Click a plate or its objects to activate it (the camera glides over). Each plate row
  has an eye (⌥-click shows only that plate), and a toggle sits beside the plate tabs.
- **Several filaments slice and print natively.** On the H2D each filament gets a nozzle (from
  its setting, else its spool's place, else spread over both). Layers are ordered for few
  changes, and changes use Bambu's own H2D template. Flushing in one nozzle follows a colour
  estimate calibrated to Bambu Studio 2.09. A prime tower takes each change (a simpler tower
  than Bambu's: no ribs or ironing). The idle nozzle cools while it waits and pre-heats in
  time. `print` maps each filament to its tray and checks that tray's nozzle. The preview can
  colour paths by filament. The start sequence and change blocks match Bambu Studio's output
  for the same two-colour flower plate, except for the order filaments start in.
  - **Tried on the H2D 2026-11-22 and it failed:** the change hung (F-20). Not usable for a real
    print until that is understood.
  - Not built: flushing into infill or supports, Bambu's rib-wall tower, painted colours.

## Second feedback round (built 2026-11-15)

- **Panes fold instead of closing.** Clicking the active tab of a split dock, or the chevron,
  folds that pane to its tab strip (a column of icons in the bottom dock). Panels closed in
  older layouts come back folded once (`layout_version` 3). "Hide" still takes a panel out;
  every pane's menu can add it back.
- **An empty plate is a starting point:** `empty_plate` is an info note, shown green as "No
  objects, ready to start". All objects hidden is a warning (`all_hidden`).
- **Drag models from the Files panel** onto a plate row, the Plates panel or a spot in the
  viewport.
- **Imports land clear of other objects** (`settle_import`): one block, nearest free spot, else
  a new plate, with a note. Nothing that was there moves; `add_object`'s last resort is a new
  plate too, not re-arranging the plate.
- **Spools name themselves** from brand + line + colour (Bambu's colour names for Bambu spools,
  the nearest of 40 common names otherwise) until the user types a name.
- **Design-app drag keys:** ⌥-drag copies, ⇧ locks X or Y, ⌘ moves with no snapping (it replaced
  ⌥ fine snap), and ⌘D repeats the last copy's step (`duplicate_object offset`). ⇧-drag on empty
  space still pans.
- **Push/Pull** (P): pull or push a flat face; a `push_pull` shape step, `update_object
  push_pull` for agents. Flat faces only; tapered walls and curved faces later.

## OpenSCAD and STEP (built 2026-11-16)

- **STEP import** (`.step`, `.stp`): monstertruck reads and tessellates the solids (0.05 mm
  chord), assemblies are placed, and inch or metre files are scaled to mm. One object per
  solid.
- **Live OpenSCAD variables:** a `.scad` import's customizer variables show in the Parameters
  panel (sliders with the file's ranges, drop-downs, checkboxes, text). Changing one re-renders
  with `-D`; the file is never edited. Stored as `vars` on the `import` node; numbers may be
  expressions over project parameters. `set_params {object}` for agents.
- **Export to OpenSCAD** (`export x.scad`, the `[scad]` button, File ▸ Export OpenSCAD…):
  project parameters as customizer variables, one module per object, small helper modules for
  only3d's primitives (rounded slabs, finished cylinders, slots, prisms, teardrops), `.scad`
  imports as `include` with their overrides. What OpenSCAD can't express (Push/Pull blocks,
  STEP/3MF meshes) goes in as a polyhedron or an STL beside the file. Renders to within 0.1 %
  of only3d's volume in the test.

## Friction from real prints (2026-11-20 to 2026-11-22)

Found while printing a five-plate project on the H2D with an agent driving only3d. IDs continue
from `docs/backlog.md` (F-19 is the last there); move them into its tables when its open edits
land. Sizes are rough guesses. "Seen" gives the print or code, so each can be reproduced.

**Do first:** F-20 (F-21 is fixed: a multi-filament print is no longer offered as if it worked), then F-25
and F-40 (F-29 is fixed), then F-22.

**Done when:** a stopped print can be continued, and a nearly empty spool used up, with no G-code
checked by hand; and a two-filament print has run on the H2D with the user there.

### A print went wrong

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-20 | bug | **A filament change partway through a print hung the H2D** | Seen: P-0023 (one change, A4 → A2, same right nozzle, at layer 5). It stayed in "Changing filament" for over 20 minutes with the new filament loaded, the nozzle steady at 210 °C and no HMS or print error; pause and resume did nothing, so it had to be stopped. The change block follows Bambu's H2D template, so the cause is unknown (firmware or our G-code). The load at the start of a print works (P-0028, about 90 seconds). Checked 2026-11-26: re-slicing P-0023's plate gives the same grams (45.7 g and 20.6 g, `filament_maps` 2 2 2 2), and its change block follows the 20260528 template line for line. Its uncommented `SYNC T…` lines are not the cause: Bambu Studio registers `SYNC` for its time estimate and writes it to the printer unchanged too. Next: a tiny two-filament block with the user there, a diff against a two-filament plate sliced in Bambu Studio's window (its command line crashes on two filaments), then a fix | M |
| F-21 | bug | ~~The preflight said a multi-filament print was fine~~ **Fixed 2026-11-24** | `print` returned `untested: null` and every checklist line ✓, although V5 in readiness.md says it was never run. Show "not yet verified on this printer" and require an extra yes, until F-20 is closed. Now: the preflight says "not verified" (`[!]` line, `multi_filament` in its data) and `print` needs `multi_filament_ok: true` too; Send to printer has a "Start it anyway" tick. The registry's `multi_filament` step for each printer decides it, so marking the H2D `tested` lifts it once F-20 is closed | S |
| F-22 | feature | **Continue a stopped print from layer N** | A cancelled job can't be resumed, so four good layers looked like scrap. Done by hand in P-0028 and **it completed**: 58 of 58 layers, about 1 h 32 from start to finish; the joint has not been inspected. The steps are below under "Workarounds that worked". Proposal: `print {continue_from: N}`, which takes the finished height from the stopped job, keeps the bed hot, skips levelling and calibrations that could touch the part, checks every move against what is on the plate, asks the user to confirm the part has not moved, and leaves the project as it was (by hand it meant editing the part, so the open project is now a version with a foot) | L |
| F-23 | feature | only3d can only send a slice it just made | A prepared `.gcode.3mf` can't be sent; the only ways to print one are a USB stick or Bambu Studio. Proposal: print a file (with the same preflight, checks and approval) | M |
| F-24 | feature | No control over what the start sequence does | `bed_leveling` and `timelapse` are the only switches. The levelling area is the whole footprint, so it can touch a part already on the plate, and the nozzle offset calibration still runs. Proposal: choose levelling area, nozzle offset, flow and first-layer checks per print | S–M |
| F-26 | ux | Running out of filament is not a planned step | Seen twice. P-0017 paused on `0700_8011`; the user fitted another spool in the same slot, resumed, and the toolhead clicked afterwards (the leftover end is the likely cause; the next test block was fine). P-0028 ran out about 90 seconds before the end; the user moved a spool from A4 into A2 and resumed within a minute, with no problem reported so far. Proposal: a guided swap (what is still in the tube, when to clear it, what to check after resuming), and a planned change at a chosen layer once F-20 is fixed | M |
| F-43 | feature | ~~Stopping a print lets the part go cold~~ **Fixed 2026-11-26** | After the stop the bed target went to 0 and it fell from 55 to 51 °C in a few minutes; the user wanted to keep the part, so it was set back to 55 °C by hand. Proposal: on stop, offer to hold the bed while the part is unfinished. Now: `printer_control` stop takes `hold_bed` and sets the bed back to its print temperature after the stop (the approval says so). Without it, a stop with a part on the plate says the bed is cooling and how to set it back. The window's Stop dialog doesn't offer it yet | S |
| F-44 | feature | An object can't sit above the plate | Objects rest on the plate, so a body that starts at z 0.68 needed a 6 mm foot, `position` arithmetic and `bottom_layers` 0, and was flagged as a 24,000 mm² overhang. Proposal: a z offset for an object (part of F-22) | S–M |

### Spools that can't be trusted

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-25 | bug/ux | **Grams left are treated as fact, and they aren't** | Seen: a spool listed at 91 g ran out after about 46 g; another went from 180 to 157 g with no print; a third read 4% (45 g), then 51 g after it was put back, and 2% (24 g) when 21 g was still to print, which it just made. The preflight passes a job needing 45.7 g from "51 g". Proposal: show an uncertainty (the AMS reports whole percent steps), warn when a job needs most of what is left, and ask to weigh | M |
| F-38 | bug | ~~The default empty-spool weight is wrong for some spools~~ **Fixed 2026-11-26** | 250 g is assumed for all. One spool weighed 257.6 g while still holding about 48 g (it was then printed until it ran out), so its true empty weight is about 210 g, and 250 g gave 8 g left. Take the tare from an emptied spool of the same kind, and show which figure was used. Now: Weighing a spool that ran out saves its scale reading as its empty weight; new spools of that brand and line (typed or found by RFID) start from the newest measured one; `spool_weigh` says whether the empty weight it used was measured or assumed | S |
| F-39 | bug | ~~A spool that ran out still shows grams~~ **Fixed 2026-11-26** | Seen twice: a spool kept 45 g after its run-out (P-0017), and another kept 8 g (P-0028). Set it to 0 when the printer reports `0700_8011`, and log it. Now: On `07xx_8011` the spool in the active nozzle's tray goes to 0 g (a `manual` ledger entry "ran out at layer N"), once per run-out, so a fresh spool put in that slot during the pause keeps its grams | S |
| F-40 | feature | **Nothing said when the spool would run out** | The agent worked it out from the grams per layer and the estimate, and could only give a wide window (a spool estimated at 24 g against 21 g needed ran out about 90 seconds before the end). only3d already had the signals: an "A2 spool removed" event at 17:58, then an HMS at 18:08:59 and the pause at 18:09:28. Proposal: forecast the layer and time with an uncertainty in the preflight and while printing, notify at the first of those signals, and say which spool to have ready | M |
| F-41 | bug | After a spool is swapped mid-print the inventory is wrong | The new spool went from A4 into A2, but the AMS still shows A2 as the old spool's tag (0%) and the ledger charged everything to the old spool; the spool that moved is listed on the shelf. Proposal: after `0700_8011`, ask which spool went in (or re-read its tag when idle) and split the charge at the pause | S–M |

### The printer link

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-27 | ux | ~~The printer's address changed and only3d lost it~~ **Fixed 2026-11-26** | It moved to another subnet. It was found by scanning a port by hand, and the saved address had to be edited in `printers.json` because `printer_add` asks for the access code again. Proposal: find it by serial on every reachable subnet, and allow changing only the address. Now: When the saved address doesn't answer, only3d listens for the printer's serial (SSDP), then looks for its pinned certificate on port 8883 in this computer's /24 and the old address's /24, saves the address it finds and logs `printer_connection`. `printer_add` with a name and a new `host` keeps the access code and the pin. Not tried against the real printer yet (it wasn't reachable from this network); a printer on a network that isn't one of those two /24s still needs `printer_add` | S |
| F-28 | bug | ~~`printer_wait` returns at once while any alert is standing~~ **Fixed 2026-11-26** | It returned "after 0 s" whenever an HMS was present, so it could not watch a start. `wait_for_event` works. Wait for a change instead. Now: Alerts standing when the wait begins don't end it; a new fatal or serious HMS, or a new print error, does | S |
| F-29 | ux | ~~An approval expires after 5 minutes and nothing says so~~ **Fixed 2026-11-25** | A stop request lapsed because nobody looked at the window, and the next one came back `denied_by_user`. Proposal: a macOS notification with the action, a longer or extendable wait, and the window's id in the result. Now: a desktop notification when a request arrives and when it lapses (macOS and Linux; Windows has none yet), 15 minutes instead of 5 (in the window and over MCP elicitation), and `approval_timeout` says "not done" and names the window. When one request lapses and the next takes its place, the dialog's buttons and Esc wait 0.8 s, so an answer meant for the old one can't land on the new one. Why the next request came back `denied_by_user` isn't known; that is one possible way | S–M |
| F-30 | bug | The chamber camera is unreliable, and failures look alike | Seen: timeouts, `camera_busy` (another only3d process held it for 20 s), and a closed stream, next to the printer's own failures (`0C00_0300_0002_001D`, `0C00_0400_0002_0026`, `0C00_0100_0002_0008`, and `0C00_8034`, which pauses a print before its first layer). One shared camera reader per printer, and say whose fault it is. A preflight with no picture should say so. Branch `camera-grab` may cover part of this | M |
| F-31 | ux | ~~Some printer codes have no text~~ **Fixed 2026-11-26** | `0500_0200_0003_000A` shows only "common (mainboard)". Show the code's own text or say it is unknown. Now: Bambu's list gives `0500_0200_0003_000A` an empty text, and only3d showed that. Empty texts are skipped, a code without text says so (and whether Bambu Studio's list is installed), and print errors are looked up too (`0700_8011`: "AMS filament ran out") | S |
| F-32 | bug | ~~A print was started but the call reported "Connection closed"~~ **Fixed 2026-11-24** | Seen 2026-11-21: the job was running, and repeating the call would have sent it twice. Make the start idempotent, or return the job on reconnect. Now: `print` refuses with `already_started` while the printer prints a job of the plate's name, or for 5 minutes after this window sent the same G-code there unless the printer has moved on since. A lost answer to an approved call now says the call may have run, instead of "nothing was done". What closed the connection is still unknown (an unanswered approval then ended after 5 minutes, before the link's own 10-minute limit, so that wasn't it) | S–M |
| F-42 | feature | ~~A stuck stage is not reported~~ **Fixed 2026-11-26** | In F-20 it was about six minutes before anyone asked the user what the toolhead was doing; the stage, progress and temperatures had not moved. Proposal: an event and a notification when a stage runs far past its usual time (filament change over 4 minutes). Now: A stage of a running print that runs past its usual time with the same stage and layer logs `printer_stuck` once: 4 min for a filament change, load or unload, 30 for chamber heating, cooling and purifying, 15 otherwise; pauses that wait for the user don't count. The window notifies, and `printer_wait` through it stops waiting | S |

### Working with agents

| ID | Type | Friction | What we know / proposal | Size |
|---|---|---|---|---|
| F-33 | bug | ~~Looking at G-code fills the print history~~ **Fixed 2026-11-26** | Every `export` of `.gcode` or `.gcode.3mf` adds an EXPORTED record: five in one afternoon (P-0022, P-0024 to P-0027). Don't record a plain export, or hide those records. Now: Exports are still recorded (a file printed from Bambu Studio traces back to them) but `print_history` and the Prints panel leave them out and count them, and exporting the same file again replaces its earlier record. Since 2026-12-31 an export has its own id (`E-0001`) and takes no print number; it becomes a print, with the next `P-` number, when a printer is seen running the file | S |
| F-34 | bug | An open window's project changed under an agent | Seen once: a session the agent had used now held an untitled project with an object it had not made. Cause unknown. The agent has to check the project's title before it writes | S |
| F-35 | ux | ~~`printer_status` is long~~ **Fixed 2026-11-26** | About 8 KB of JSON each time, and agents poll it. Add a short form. Now: `printer_status {brief: true}`: the status line, temperatures, the active nozzle's tray and the alerts; about a third of the full object's size or less | S |
| F-36 | bug | Overhang and watertight warnings fire on bodies that touch | A part cut at a height and put back together reports 24,000–36,000 mm² of "overhang" at the joint, and `not_watertight`. Ignore faces that meet another body | M |
| F-37 | feature | No two filaments by height | `split_object` puts the halves side by side, so a two-filament part by height needed OpenSCAD to cut it and `parts` to put it back. Proposal: split in place, with a filament for each part (the workaround hung, F-20) | M |

### Workarounds that worked

Until the items above are built. Both were used with the user at the printer.

**Use up a nearly empty spool.** The face that shows must not depend on it.
1. Weigh the spool, or count its loops: metres of filament are turns × π × the mean winding diameter,
   at about 3.2 g per metre for PLA.
   Don't use the 250 g default (F-38).
2. Export the G-code and add up grams per layer, so you know where a run-out would fall.
3. Print the part that shows in the new spool first (that is a new print, or the first layers of
   one). Put the nearly empty spool where nothing shows. Don't plan a filament change partway
   through until F-20 is fixed.
4. Have the new spool ready. At `0700_8011` put it in the empty slot, and resume. Only a run-out in
   hidden layers is acceptable.

**Continue a stopped print from layer N.** (P-0028.)
1. Leave the part alone and keep the filament loaded. Hold the bed at its print temperature.
2. The finished height is the first layer plus (N − 2) × the layer height. Cut the model there, on a
   layer boundary (0.2 + 0.16 × k at 0.16 mm).
3. Make the object a union of the upper part, at its own height, and a small foot (6 × 6 mm, as tall
   as the finished height) in a clear spot. Its auto brim must stay inside the nozzle's reach and
   clear of the part and any old prime tower. Set `position` so the upper part's far corner is
   where it was. Use `bottom_layers` 0 and the filament to continue in.
4. Slice. The first layer of the part is printed as a bridge at 50 mm/s: compare its extrusion per
   mm with solid infill's, which should be the same (0.0605 mm² here).
5. Export the G-code and check that nothing moves below the finished height plus 0.1 mm over the
   part before layer N. Check the Z-homing and calibration points; the bed centre must be clear of
   the part.
6. `print` with `bed_leveling: false`, because the levelling area is the whole object. Expect a
   nozzle offset calibration. Stop if the nozzle touches the part, or the first lines don't stick.

## Running alongside every phase: agents

- Eval tasks grow with every feature, for example "lay out 20 keychains on two plates",
  "align these to the box and stack them" and "calibrate PLA fit and make a 3 mm pin hole". The
  pass rate, turns and cost are tracked per release.
- MCP progress notifications for long tools. Push notifications for resources only if clients
  use them.
- Agents can point at faces and edges (selection-aware), and versions can be compared side by
  side, never overwritten.

## Later, and not doing

- **Later:**
  - colour painting and flushing into infill or supports;
  - adaptive layer heights;
  - orientation chosen for function (where holes point, which way loads run);
  - scarf seams.
- **Not doing:** our own camera AI, our own AI image-to-3D (building or hosting a model; a
  user's own model can be connected as an extension, see Ideas to explore), full assemblies and
  joints, laser and farm tools, exotic slicing, social feeds.

## Ideas to explore

Not planned or sized yet. Each one needs a look before it becomes a backlog item.

- **Endpoints to open-source generators** (2026-12-06): there are open-source programs that
  make things to print, for example topographic map makers. Give people an easy way to work
  with them from only3d and print what they make. They should not add much to only3d's size:
  they act as "endpoints" you create things with, rather than being built in.
  Plan agreed 2026-12-06, with a benchmark of maps, vases, lamps and keychains:
  `docs/design/generators.md`. Busts from pictures come in the same way, as an extension to
  the user's own API account or model server; only3d builds and hosts no model.

  Candidates to look at, from a first list (not checked or tried yet):
  - [map2stl](https://github.com/albertomors/map2stl): runs in the browser with no account or
    API key. OpenStreetMap buildings, roads, water, terrain and sea floor; exports STL,
    multi-colour 3MF or glTF/GLB, with split pieces for large prints.
  - [Your Place (3d-city)](https://github.com/yourplace3d/3d-city): enter an address to get
    terrain and buildings. Exports a watertight STL or a coloured 3MF, in one piece or in
    printer-bed tiles; works in mobile browsers.
  - [osm-to-3dprint](https://github.com/nimbus-flight/osm-to-3dprint): MIT-licensed.
    OpenStreetMap buildings and extruded roadbeds to STL, with no 1 km area cap.
  - [mapto3d](https://github.com/shantanugoel/mapto3d): one STL from OpenStreetMap data, made of
    solid extruded layers (base, water, park, roads, text) that start at z 0.
  - [map3d](https://github.com/cartesiancs/map3d): React Three Fiber and OpenStreetMap data;
    city maps with buildings and roads, exported as GLB (to convert to STL or 3MF).
