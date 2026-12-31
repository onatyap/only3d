# Changelog

## Unreleased

- **Infill as the design:** what Bambu's "When Infill Becomes the Design" post does, natively.
  - `top_layers: 0` and `bottom_layers: 0` now mean none. Before, one solid top surface and a
    solid first layer still printed, so an open mesh (grid infill with no shells) came out closed.
  - Two more infill patterns: `hilbert_curve` (one maze-like curve of right-angle turns) and
    `lightning` (trees that grow from the walls only under what needs holding up; with no top
    layers they cover the open top). Bambu presets that ask for `hilbertcurve` or `lightning`
    print them instead of grid with a warning.
  - **Height ranges:** `update_object` takes `height_ranges`, slabs between two heights that
    print with their own walls, shells, infill and speeds, like Bambu Studio's height range
    modifier: `[{"from": 1.8, "to": 2, "settings": {"infill_pattern": "lightning",
    "infill_density": 0.5}}]`. Layer heights stay the plate's. The inspector lists them.
  - Bambu projects keep them both ways: a `.3mf` import reads each object's own settings and
    its height ranges (`layer_config_ranges.xml`), and the `.3mf` export writes them, so a lawn
    set up here opens the same in Bambu Studio. Settings only3d does not keep are named.
  - `add_object` takes `settings`; before, it dropped them without a word.

- **Texts for more printer alerts:** only3d now downloads Bambu's code list for a connected
  printer's model (the list Bambu Studio and Handy use), at most once a day, so alerts have
  their texts without Bambu Studio installed and as new as Bambu's. It sends the model part of
  the serial and nothing else; `ONLY3D_HMS_URL=off` turns it off. A code Bambu leaves without
  text (0500_0600_0002_0014, for one, is in every model's list with an empty one) no longer
  reads "look it up": the alert says Bambu gives none, what the code itself tells (a serious
  alert from the mainboard), what Bambu says of the nearest codes of the same part, and links
  Bambu's page for it. `printer_alert` returns these as `described`, `related` and `url`.

- **Hidden printer alerts no longer block a print (F-56):** after a print, the H2D can raise
  `0500_0600_0002_0014`, which means its live-view camera service is down. Bambu hides it (its
  code list has the code with an empty text), so the printer's screen shows nothing to clear,
  and only3d refused to print until the printer was power-cycled. Alerts Bambu hides are now
  notices in the preflight. They say that Bambu hides them, and camera alerts name their camera:
  "the live-view camera is down; printing still works; a printer restart brings the camera
  back". While that alert is active, `printer_camera` returns `camera_service_down` with that
  advice, and the preflight skips the plate photo and says so.
- **Print despite an alert without a description:** a fatal or serious alert that Bambu's list
  doesn't have still stops a print, and `printer_alert` now offers `ignore_for_print` for it
  (a button on the alert in the Printer panel). An agent needs your approval; it holds for one
  print, started within an hour. Alerts with a description are still cleared on the printer.
- **The live view stays on one camera connection (F-57):** the Printer panel's camera used to
  open a new connection to the printer's RTSPS stream for every picture, about one every three
  seconds, and that is suspected (not proven) of taking the H2D's live-view service down until
  the printer is power-cycled. It now opens one connection, reads a picture a second from it,
  and closes it properly (an RTSP teardown) when the Camera section is hidden and when only3d
  quits. `printer_camera` and the print preflight's plate photo take their picture from that
  connection while it is open instead of opening a second one. A connection is only cut
  without a teardown when it hasn't closed four seconds after being asked. While the printer's
  status says it isn't serving the live view (`ipcam.rtsp_url` is `disable`), only3d doesn't
  connect to the camera and returns `camera_off`; `printer_status` data now has `rtsp_url`.
- **Generators:** `generate` runs a parametric generator and adds what it makes as objects whose
  values can be changed and run again (`set_params` with `object`, or the Parameters panel). Two
  are built in, a vase and a two-part table lamp, and any CadQuery or build123d script works as
  it is: its top-level assignments are the parameters and what it shows is the result, with
  names and colours kept. Nothing ships with only3d: a pinned uv, Python and the pinned packages
  are fetched into `~/.only3d/generators` the first time. A generator is third-party code, so the
  user adds each one once (`generators` with `action: "add"`; an agent's request is shown for
  approval with the script and what it fetches), and a changed script needs adding again.
  `generators` also lists them and takes one out. The manifest format is in `generators/README.md`.
- **A GitHub link as a generator:** paste a link to any agent that talks to only3d and it calls
  `generators` with `action: "repo"`. only3d downloads the repository at one commit (nothing
  runs), keeps it under `~/.only3d/generators/repos`, and lists what it can run: OpenSCAD files
  (run straight away through OpenSCAD, with their customizer variables), CadQuery and build123d
  scripts and generator manifests (added with the user's approval, which names the repository,
  commit and licence). For another Python library the agent can send a short wrapper script; for
  a web app or a model that needs a GPU it says so, and the user imports what they export. The
  steps reach every agent the same way: the MCP instructions, the `add_from_link` prompt and
  `generators` with `action: "guide"`. `generate` takes a `.scad` path too.

## 0.3.0 (2026-12-03)

Gyroid infill and Arachne walls, updates in one step, printers that refuse only3d's commands
explained before you approve, and fixes for friction found while printing (roadmap F-27 to F-55).

- **Gyroid infill:** `infill_pattern: gyroid` (and Bambu presets that ask for it) prints the
  gyroid's waves, which change with height, so the infill is about as strong every way and looks
  even through translucent parts. Its line length matches Bambu Studio 2.09's at 15% on the H2D
  presets (6.83 g against Bambu's 6.90 g on a 30 mm cube).
- **Arachne walls:** `wall_generator: arachne` (and Bambu presets that ask for it) lays wall
  loops only where two full lines fit, and fills what is thinner with lines as wide as the part
  is thick: thin fins and lettering that classic walls skipped are printed, a wall between one
  and two lines wide gets one line instead of an overlapping loop, and the sliver between the
  last wall and the infill is filled. `min_bead_width` and `min_feature_size` come from the
  preset (85% and 25% of the nozzle). A thin-walled test part: 1.97 g against Bambu Studio's
  1.99 g.
- **A slice says what it prints (F-54):** a process preset that asks for an infill only3d's
  slicer doesn't have (cubic, lightning…) gets a warning naming the grid it prints instead, and
  the G-code's config and `project_settings.config` name what was printed. An `infill_pattern`
  or `wall_generator` set with `set_process` is written there too, and reaches Bambu Studio
  projects. OrcaSlicer's `rectilinear` infill now prints as rectilinear instead of grid.
- **A printer that refuses only3d's commands (F-55):** alert `0500_0500_0001_0007`, which
  Bambu's list leaves without text, now reads as what it is: the printer accepts only
  Bambu-signed commands (cloud mode, or Developer Mode off). While it shows, the print preflight
  fails before anyone is asked to approve. A start the printer refuses this way, or answers only
  with that alert, returns `printer_auth_required` ("not printing; the printer stays idle"),
  records no print and charges no spool. The print dialog then offers *Open in Bambu Studio*
  (the plate as only3d sliced it, ready for Print plate) and the LAN Only and Developer Mode
  steps for the printer's model, with a check once they're done. Agents get the same:
  `printer_lan_mode` (steps per model; `check: true` connects again and says what it sees) and
  `export` with `open: true`. The steps for every Bambu model:
  [docs/lan-only.md](docs/lan-only.md).
- **New versions, quietly:** when a newer only3d is out, the window's status bar shows a chip
  (and keeps showing it across restarts until you update or skip that version); agents get one
  line in `describe`, once per session, to pass on. Clicking the chip shows what changed with
  **Update now**, which downloads the file for your computer from the release, checks it against
  the release's `SHA256SUMS.txt` and installs it: the app replaced on macOS, the installer run on
  Windows, the AppImage or binary replaced on Linux (a .deb is downloaded and the `sudo apt
  install` command given). Then **Restart**. Agents: `update` (what's new) and `update` with
  `install: true` (the user approves it in the window); the window answers an agent's install at
  once, with Restart, or on Windows by closing so the installer can finish (asking first about
  unsaved changes). Terminals: `only3d update` and
  `only3d update --check`. Release notes now carry the version's "What changed".
- **Windows details:** the programs carry only3d's icon and version details, and the installer says what it changes and what only3d sends over the network ([docs/privacy.md](docs/privacy.md)). Releases can be signed through SignPath Foundation ([docs/code-signing.md](docs/code-signing.md)).
- **A run-out empties the spool:** when the printer reports that filament ran out
  (`07xx_8011`), the spool in the active nozzle's tray goes to 0 g in the ledger, once per
  run-out, so a fresh spool put in the same slot during that pause keeps its grams.
- **Empty-spool weights are measured, not assumed:** weighing a spool that ran out records its
  real empty weight (one Bambu spool weighed 210 g, not the assumed 250 g), and new spools of
  that brand and line start from it. `spool_weigh` says which empty weight it used and whether
  it was measured or assumed.
- **A printer that moved is found again:** when the saved address doesn't answer, only3d looks
  for the printer by its serial and by its pinned certificate on this computer's network and
  around the old address, then saves where it is now. `printer_add` with just a name and a new
  `host` changes only the address; it keeps the access code and the pinned certificate.
- **A stuck stage is reported:** a stage of a running print that runs far past its usual time
  with nothing moving (a filament change over 4 minutes) logs `printer_stuck`, sends a
  notification from the window, and ends a `printer_wait`.
- **Stopping a print can keep the bed hot:** `printer_control` stop takes `hold_bed`, so the
  part stays put to be continued. Without it, a stop that leaves a part on the plate says the
  bed is cooling and how to set it back.
- **`printer_wait` waits:** an alert that was already standing when the wait began no longer
  ends it after 0 s; only a new alert or print error does.
- **Alert codes always say something:** a code whose entry in Bambu's list is empty, or that
  isn't in it, says so instead of showing nothing. Print errors (such as `0700_8011`, filament
  ran out) now show their text in the status, the event log and the preflight too.
- **A short printer status:** `printer_status {brief: true}` returns a few lines and a small
  object (state, progress, temperatures, the active nozzle's tray, alerts) instead of ~8 KB.
- **Exports stay out of the print history:** exporting G-code no longer adds a print to the
  history and the Prints panel (it is still recorded, to trace it if it's printed from Bambu
  Studio or Handy), and exporting the same file again replaces its earlier record.

## 0.2.0 (2026-11-26)

- **Approval requests you can't miss:** a stop request lapsed after 5 minutes because nobody
  was looking at the window. A desktop notification now announces each request, and another
  says when one lapses (macOS and Linux). Requests wait 15 minutes, and the agent is told the
  request lapsed, that nothing was done and which window it waited in. When a lapsed request
  gives way to the next, the dialog's buttons wait a moment, so a click meant for the old one
  doesn't answer the new one.
- **A print isn't started twice:** an agent's print call reported "Connection closed" while
  the print was running, and repeating it would have sent it again. `print` now refuses a plate
  the printer is printing, or one this window sent minutes ago that the printer may not show
  yet, with `already_started`. When an agent's connection to the window drops during a print
  or another approved action, it's told the action may have been done and to check first,
  instead of that nothing was done.
- **Long waits through the window:** `printer_wait` and `wait_for_event` called through an
  open window failed after ten minutes, reported as the window having closed, even when asked
  to wait up to an hour. They now wait as long as they ask.
- **Multi-filament prints say they're unverified:** a filament change partway through a print
  hung the H2D, yet the preflight ticked every line of a multi-filament plate. Now it says
  multi-filament printing isn't verified on that printer, and the print needs an extra yes: a
  "Start it anyway" tick in Send to printer, or `multi_filament_ok: true` from an agent (asked
  for before the approval dialog appears, whose title then says so too). Printers whose
  multi-filament prints are verified (`multi_filament` in `profiles/printers.json`) don't ask.

- **Timelapses:** Send to printer has "Record a timelapse" (remembered for the next print), and
  the Printer panel lists the videos on the printer with their thumbnails and the print each
  shows, to download, open or delete. For agents, `printer_files` takes `timelapses`
  (how many thumbnails to attach). Downloads from the printer stream to disk and fail instead of keeping a file
  that arrived short. Another maker's printer refuses `print` with `timelapse` instead of
  ignoring it.
- **Uploads to other makers' printers:** two started at the same moment could share a temporary
  folder, and one printer get the other's G-code. Each now has its own.
- **.scad imports no longer fail now and then on macOS:** OpenSCAD could crash as it started
  (a race in the Qt it ships with), and the import failed with "OpenSCAD failed:" and nothing
  after it. only3d now runs OpenSCAD in the C locale, which takes away what the race needs, and
  a crash is reported as one. OpenSCAD's output is the same in any locale.
- **Print trace as a card:** a print opened in the Prints panel shows how it ended, when it ran
  and for how long, the estimate against what was charged to spools, its objects and filament
  (spool and tray), and the project version, instead of the trace as text. From there you can
  print it again, show the project file, record how it ended and keep a note. A print that
  charged no spool says so.
- **Panels that use their room:** in the side docks a pane whose content is shorter than its
  share lends the rest to the panes that scroll, so a short plate list no longer sits empty
  above a scrolling Inspector; drag a splitter and those panes keep the size you gave them.
  The Inspector leads with the object and its transform, whose fields now span the panel;
  Arrange comes after, shows only the rows the selection can use, spreads its buttons across
  the width, and starts folded for a single object. The Checks pane folds to its tab while
  every check passes and opens when one doesn't (open it yourself and it stays open).
- **Smaller fixes to the panels:** panel titles are cut short before their buttons instead of
  running under them; unticked checkboxes and radio buttons have a visible edge; a click on a
  spool opens its actions (they were only on right-click); the Print panel has Slice and Print
  buttons, and the empty preview a Slice button; the hint line under the view drops whole
  hints to fit instead of ending in "…".
- **Tool forms with fields:** running a tool from the palette, or from a button that opens one
  (temperatures and fans, AMS slots, drying, weighing a spool, adding a printer), now shows its
  arguments as fields built from the tool's schema: numbers with their unit, yes/no, choices
  with what each does, lists, and the optional ones folded under "more options". Access codes
  are typed out of sight. "json" switches to the same arguments as JSON and back. The answer
  shows the tool's text and the data it returned as a tree, with "copy data" for all of it.
- **Printer alerts you can answer:** the Printer panel shows each alert as a card with Bambu's
  description, and the alert that paused a job has the answers Bambu offers as buttons
  (`printer_alert`). The status text block is gone: nozzle sizes sit on the nozzle rows, an
  external spool is listed under the AMS, a printer that doesn't answer is reported once, and
  "copy status" copies the text.
- **Dry filament from only3d:** `printer_ams` actions `dry` and `stop_drying` start or stop
  drying in an AMS 2 Pro or AMS HT, with the command Bambu Studio sends. The temperature and
  time default to Bambu's preset for the loaded filament, and Bambu Studio's limits hold: the
  AMS's temperature range, 1–72 h, a cap during a print, and no start while another loaded
  filament's end would soften and clog its inlet. An agent's start waits for your approval;
  stopping doesn't. The Printer panel has "dry…" and "stop drying" buttons on each AMS that
  dries.
- **Asks before losing changes:** closing the window, quitting, New, Open, Open Recent, or
  opening a project from the file tree, a preview or a drop asks Save / Don't Save / Cancel
  when the project has unsaved changes, like other document apps. Save on a project that has
  no file yet opens the Save panel, and the window closes (or the other project opens) once the
  save lands. ⌘Q (Ctrl+Q elsewhere), Close Window, the window's close button, and on macOS
  quitting from the Dock or at log out all ask. The title bar says "Edited" while there are
  unsaved changes; on macOS the close button shows a dot.
- **Every Bambu Lab printer:** only3d now carries all of Bambu Studio's printer profiles and
  slices for the A1, A1 mini, A2L, P1P, P1S, P2S, X1, X1 Carbon, X1E, X2D, H2D, H2D Pro, H2S,
  H2C and H3C.
  - `set_printer` moves the plate to the printer's own process and filament presets, and the
    plate takes that printer's size and nozzle reach.
  - The start G-code of 12 of them matches Bambu Studio's command line line for line.
  - [docs/printers.md](docs/printers.md) is the public list of what's tested on which printer,
    generated from `profiles/printers.json`.
  - `print` refuses a plate sliced for another model than the printer it goes to, and warns
    before the first print on a printer nobody has printed on with only3d.
  - The X1 and P1's front-left corner, where they wipe the nozzle, is hatched on the plate;
    `check` flags an object in it, and placing and arranging keep out of it.
  - Travels accelerate as Bambu Studio sets them: the first layer's own rate, and gently for a
    short hop onto an outer wall.
- **Other makers' printers:** OrcaSlicer's profiles for about 70 more makers (Prusa,
  Creality, Voron, Anycubic, Elegoo, Qidi, Sovol, Snapmaker...) are built in: 1,183 of their
  1,198 printer presets slice (tools/printers_sweep.py), with the G-code each printer's firmware
  expects (Klipper, Marlin 2, RepRapFirmware, absolute extrusion, firmware retraction, delta
  printers' round plates). [docs/printers.md](docs/printers.md) lists 455 printers.
  - `printer_add` takes Klipper (Moonraker), OctoPrint and PrusaLink printers; `print` uploads
    and starts on them after the same checks and approval, and `printer_status` reads them.
  - The template engine reads PrusaSlicer's and OrcaSlicer's macro statements.
- **Heating asks you:** an agent heating the nozzle or bed now waits for your approval even when
  the printer is idle, as it already did mid-print, so nothing heats up while nobody is watching.
  Turning a heater off still needs no approval.
- **Approvals can't be skipped with positional arguments:** a tool's input must now be an
  object of named arguments. An array was read as the fields in order, so `[null, true]` could
  carry a `confirm` the approval check never saw: an agent could heat, stop a print, delete
  printer files or load filament without asking you, and from a shell start a print.
- **Assemblies:** the new `assembly` tool shows printed parts fitted together with bought
  hardware that is never printed (a parachute, a motor), saved with the project, and reports
  bodies that overlap. `render {"assembly": true, "cut": {"axis": "y"}}` draws a cutaway.
- **Inputs fail where they're wrong:** a bad tool input names the field, down into shape trees
  (`add_object.shape.children[1].size: expected 3 values, got 2`), and says what it takes.
  Per-object settings are checked when saved: Bambu's `brim_type` points to `brim_width`, and
  plate-wide keys point to `set_process`. `settings_catalog` marks the keys an object takes.
- **Print preflight shows the trays:** `print` without confirm lists every AMS and external
  tray as the printer's screen names it (A1, ext left), with the spool's name, colour and what's
  left, and which tray each filament prints from. A tray of another product line or colour than
  the project's is asked about, never ticked; an agent's print stops with
  `filament_choice_needed` until a tray is chosen. The window's Send to printer dialog has a tray
  picker for each filament: a tray that isn't the project's filament starts unpicked, and Start
  print stays off until every filament has a tray and the preflight passed for that choice. A fatal or serious HMS error stops the print
  until it's cleared, and each filament's grams are checked against its spool or the AMS
  reading. `printer_status` names trays the same way.
- **Tree supports, natively:** `support` builds tree supports when the preset asks for them
  (Bambu's do) and straight columns with `support_type: normal`, without a trip through Bambu
  Studio. `support_interface_filament` prints the roof in another filament slot (a support
  material, or PETG under PLA) with no gap, on the H2D's other nozzle, primed on the tower.
- **Fixes:** a per-object `brim_width` now prints (the plate's brim was used before). `check`
  keeps a tip-over or overhang finding as Info, with what covers it, once a brim or supports
  are set. A boolean whose result is empty (a cutter in a tube's hollow) is empty, not an error.
- **ARM64:** Windows and Linux builds for ARM processors.
- **Graphics:** only3d draws with a graphics card when there is one, then a built-in GPU, and
  software only as a last resort. It prefers DirectX 12 on Windows and Vulkan on Linux.
  - `only3d gpu` lists the adapters and marks the one in use.
  - Preferences shows the adapter, and software rendering gets a notice.
- **Idle window:** it no longer redraws four times a second. It wakes for agents, the printer,
  new files and timers that are due, so an idle window uses no CPU.
- **Windows:**
  - Connect an Agent finds Claude Code (`claude.exe`, or `claude.cmd` from npm) and registers
    it.
  - Claude Desktop from the Microsoft Store also gets only3d in its own copy of the config.
  - The installer puts `only3d` on PATH, and the uninstaller takes it off.
  - `only3d mcp` started by a windowed app no longer leaves a console window open.
  - Paths are plain `C:\…`, without the `\\?\` prefix.
- **Wording:** hints and labels say Ctrl, Alt and Shift on Windows and Linux.
- **Crash reports:** a crash leaves a report in `~/.only3d/crashes`, and the next start offers to
  open it or report it on GitHub.
- **Licences:** the apps ship `THIRD-PARTY-NOTICES.txt` with the licence of every package they
  are built from.

## 0.1.0 (2026-11-17)

First pre-release: macOS (universal), Windows (installer and zip) and Linux (AppImage, .deb,
tar.gz), unsigned.
