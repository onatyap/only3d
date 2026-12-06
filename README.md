# only3d

3D modelling, slicing and printing for Bambu Lab printers and hundreds of others, built for AI
agents. Written in Rust.

Every action is a tool. The desktop app, the CLI and the MCP server all call the same tools. Your
agent can design a part, check it, slice it and watch it print, and you see each step live in
the app.

![only3d](crates/only3d-gui/screenshots/model.png)

## Download

Get the latest build from [Releases](https://github.com/onatyap/only3d/releases): a `.dmg` for
macOS (Apple silicon and Intel), an installer or a zip for Windows, and an AppImage or a `.deb`
for Linux. Windows and Linux have x64 and ARM64 builds. The builds aren't signed yet, so macOS
and Windows ask you to allow them the first time; the release notes say how. The Windows
installer also puts `only3d` on your PATH.

Then connect your agent: **only3d ▸ Connect an Agent** in the app, or
`only3d mcp install claude-code` (or codex, gemini, antigravity, opencode, kimi, cursor, skill).

### Or ask your agent

An agent that can run commands on your computer (Claude Code, Codex, Gemini CLI) can install
only3d and connect itself. Paste this:

```text
Install only3d for me from https://github.com/onatyap/only3d/releases (the newest release),
check the download against SHA256SUMS.txt, and connect yourself to it with
`only3d mcp install`. Tell me if anything needs my password or a click.
```

The prompts below give your agent more to go on for each system. They suggest a route rather
than insist on one, so the agent can still adapt to your machine.

<details>
<summary>macOS</summary>

```text
Install only3d from https://github.com/onatyap/only3d/releases (the newest release).
- The file to use is only3d-<version>-macos-universal.dmg (Apple silicon and Intel). Check it
  against the release's SHA256SUMS.txt before opening it.
- Mounting it with `hdiutil attach -nobrowse` and copying only3d.app into /Applications with
  `ditto` works without the drag-and-drop window. If /Applications isn't writable,
  ~/Applications is fine. Detach the disk image afterwards.
- The program inside is /Applications/only3d.app/Contents/MacOS/only3d. Use that full path to
  connect yourself: `<that path> mcp install <your name>` (claude-code, codex, gemini, cursor…).
- The app isn't signed with an Apple Developer ID yet. A copy downloaded from the command line
  usually opens anyway; if macOS blocks it, tell me to allow it in System Settings ▸ Privacy &
  Security ▸ Open Anyway rather than changing security settings yourself.
- Then tell me to start a new session so your only3d tools load.
```

</details>

<details>
<summary>Windows</summary>

```text
Install only3d from https://github.com/onatyap/only3d/releases (the newest release).
- The file to use is only3d-<version>-windows-x64-setup.exe, or -windows-arm64-setup.exe on an
  ARM PC. Check it against the release's SHA256SUMS.txt (Get-FileHash) before running it.
- The installer runs without any windows when started with /S, and needs no administrator
  rights: Start-Process <file> -ArgumentList '/S' -Wait. It installs into
  %LOCALAPPDATA%\Programs\only3d and adds that folder to my PATH for new terminals.
- Your current shell won't see the new PATH, so use the full path to connect yourself:
  & "$env:LOCALAPPDATA\Programs\only3d\only3d.exe" mcp install <your name>
  (claude-code, codex, gemini, cursor…).
- Then tell me to start a new session so your only3d tools load.
```

</details>

<details>
<summary>Linux</summary>

```text
Install only3d from https://github.com/onatyap/only3d/releases (the newest release), and check
the download against the release's SHA256SUMS.txt.
- On Debian or Ubuntu the .deb is the simplest: only3d-<version>-linux-amd64.deb, or -arm64.deb
  on ARM. Installing it needs my password (`sudo apt install ./<file>`), so give me that command
  to run rather than running sudo yourself. It puts only3d at /usr/bin/only3d.
- Without sudo, the AppImage (x86_64 only) works from ~/.local/bin: download it there, make it
  executable, and use it as only3d. If it won't start (some systems lack FUSE), the .tar.gz
  (x86_64 or aarch64) holds the plain program to put in ~/.local/bin instead.
- Connect yourself with the full path of the program you installed:
  <path> mcp install <your name> (claude-code, codex, gemini, cursor…).
- Then tell me to start a new session so your only3d tools load.
```

</details>

Tested on Windows (2026-12-04): the installer runs with no clicks, and `claude mcp list` shows
only3d as connected. A file downloaded from the command line carries no download mark, so the
unsigned-app warning shouldn't appear. The macOS and Linux prompts follow the same packages but
haven't been run end to end by an agent yet. From 0.3.0 on, asking your agent to "update only3d"
installs new versions too, after you approve.

### Build from source

```bash
git clone https://github.com/onatyap/only3d && cd only3d
cargo install --path crates/only3d
only3d mcp install claude-code     # or codex, gemini, antigravity, opencode, kimi, cursor, skill
only3d                              # opens the app; agents attach to it live
```

On Linux, install the build packages first (Debian and Ubuntu names): `pkg-config
libxkbcommon-dev libwayland-dev libx11-dev libxcb1-dev libgl1-mesa-dev libdbus-1-dev`.

Or ask your agent: *"Install only3d from github.com/onatyap/only3d and add it as an MCP server."*

## Use

Ask for a part: *"Make a 60 × 30 mm tray with 2 mm walls and slice it for PETG."* The agent
builds a parametric model, renders and checks it, then slices it with Bambu's own presets and
machine G-code for your printer.

- **Projects** are plain JSON (`*.only3d.json`). Sizes can be expressions over named
  parameters, so changing one value updates the whole model.
- **Import** STL, OBJ, 3MF, STEP or OpenSCAD. A `.scad` file's variables become editable
  parameters (needs OpenSCAD).
- **Generators:** a parametric vase and lamp, or your own CadQuery or build123d script, with
  sliders for its parameters. What they run on is fetched on first use, after you approve it. Or paste a
  GitHub link to your agent: only3d fetches the repository and finds what it can run.
- **Export** STL, OBJ, 3MF, `.scad`, `.gcode.3mf`, or a Bambu Studio project.
- **Printer actions** (start, stop, filament, heaters) wait for you to approve them in the app.

`only3d tools --brief` lists the API. The [guide](docs/guide.md) covers the rest.

## Working on this repo

Agents: start with [CLAUDE.md](CLAUDE.md) (rules, commands, layout).
[SKILL.md](.claude/skills/only3d/SKILL.md) teaches an agent to use only3d well. Copy it to
`~/.claude/skills/` to use it in any project.

## Status

Early. Used daily on macOS; the Windows and Linux builds are new and lightly tested.
- Printers: every Bambu Lab printer, and about 450 printers of 70 other makers through
  OrcaSlicer's profiles, slice with their own presets and G-code. Klipper (Moonraker), OctoPrint
  and PrusaLink printers print over the network. Prints have been run on the H2D only;
  [docs/printers.md](docs/printers.md) lists how far each printer is tested, and the app warns
  before the first print on an untested one.
- Single-filament plates slice natively and have been printed. Multi-filament plates slice
  natively too but haven't been printed yet; `export_bambu_project` hands a plate to Bambu
  Studio instead.
- Starting a print from only3d needs the printer in LAN-only mode with Developer Mode on.
- macOS only for now: opening a plate in Bambu Studio from only3d, and previews of PDFs and
  documents. Optional extras: OpenSCAD for `.scad` files, ffmpeg for the printer camera.

## Privacy and code signing

only3d has no telemetry; [docs/privacy.md](docs/privacy.md) lists everything it connects to.
[Code signing policy](docs/code-signing.md): Windows releases are to be signed through SignPath
Foundation (applied for; unsigned until then).

## License

AGPL-3.0-or-later. Includes Bambu Studio's printer profiles (AGPL-3.0). only3d isn't affiliated
with Bambu Lab.
