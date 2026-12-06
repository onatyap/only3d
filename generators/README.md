# Generators

A generator makes models from parameters. only3d runs it outside itself and brings the result in
through `import`, so each result is an ordinary object whose parameters can be changed and run
again.

Nothing a generator needs ships with only3d. The first time one is added, only3d fetches a pinned
[uv](https://github.com/astral-sh/uv) (checked against its SHA-256), and uv fetches the Python and
the packages the generator pins, all into `~/.only3d/generators`. `generators` with `action: "remove"` and
`purge: true` deletes it again.

A generator is other people's code and is **not sandboxed**. Nothing runs until the user has
added it: the approval names the script's SHA-256 and its packages, and a changed script needs a
new approval. An agent can ask (`generators` with `action: "add"` and `confirm: true`), and only the user's answer
adds it.

## Tools

| Tool | What it does |
|---|---|
| `generators` | Lists the built-in generators and added scripts. With `tool` or `path`: its parameters. |
| `generators {action: "add", tool \| path, confirm}` | Without `confirm`: what would be fetched and run. With it: the user approves, then the fetch. |
| `generate {tool \| path, params, id, position}` | Runs it and adds what it makes: one object per result, with the script's names and colours. |
| `set_params {object, params}` | Runs it again with new values. Results of the same run change together. |
| `generators {action: "repo", url}` | Fetches a GitHub repository at one commit and lists what only3d can run in it. |
| `generators {action: "remove", tool \| path, purge}` | Takes the approval back. `purge` also deletes what was fetched. |

`import_file` and the `import` shape take an added script's path too, with `vars`.

## From a GitHub link

When the user pastes a GitHub link to an agent, the agent calls
`generators {action: "repo", url}`. only3d downloads the repository at one commit (its zip, from
GitHub; nothing runs), keeps it in `~/.only3d/generators/repos/<owner>--<repo>@<commit>`, and
lists what it can run as it is, with the licence it found:

- **OpenSCAD files** that draw something: `generate {path}` runs one through the user's
  OpenSCAD, with its customizer variables as parameters. They need no adding, since OpenSCAD
  can't start programs or reach the network.
- **CadQuery and build123d scripts**, and folders with a manifest: added like any script (the
  user approves; the request names the repository, the commit and the licence), then `generate`.
- **Anything else:** it says what the repository looks like (a Python package, a web app, a
  program to build, a GPU model). For a Python library the agent can write a short wrapper and
  send it as `script` with a `name`; it is saved at the repository's root as
  `only3d_<name>.py`, and the approval says an agent wrote it. For the rest, the user uses the
  tool themselves and brings the file in with Import or `import_file`.

The folder is named by the commit, so an object made from it keeps running the same code when
the repository moves on. The steps are the same for every agent: they are in the MCP server's
instructions, in the prompt `add_from_link`, and in `generators {action: "guide"}`.

Not yet: repository code runs unsandboxed once added (the approval covers the script, not the
other files it imports), private repositories can't be fetched, and only github.com links are
read.

## A script with no manifest

Any CadQuery or build123d script works as it is:

- **Parameters** are its top-level assignments of a number, `True`/`False` or text, as in
  CQ-editor and cq-cli. A comment above one is its caption. A trailing comment gives its range,
  as in OpenSCAD's customizer: `# [10:200]`, `# [10:0.5:200]` or `# [round, square]`. A comment
  line `# [Group]` starts a group. Names that start with `_` are not parameters.
- **Results** are what it shows: `show_object(x, name="lid", options={"color": "red"})`
  (CadQuery) or `show(a, b, names=[...], colors=[...])` from `ocp_vscode` (build123d). A
  build123d shape's `label` and `color` are used too, and a CadQuery `Assembly` gives one result
  per part. A script that shows nothing gives its `result`, else the last shape it assigned.
  A mesh works as well: anything with `vertices` and `faces`, or a `(vertices, triangles)` pair.
- **Packages:** `import build123d` gets `build123d==0.14.0` and `import cadquery` gets
  `cadquery==2.8.0`, on Python 3.12, ignoring anything published after 2026-12-05. A script that
  needs something else says so in inline metadata ([PEP 723](https://peps.python.org/pep-0723/)):

  ```python
  # /// script
  # dependencies = ["build123d==0.14.0", "trimesh==4.5.0"]
  # ///
  ```

Units are mm with Z up. Parts are placed as the script places them, so lay them out as they
should print: beside each other, each resting on Z=0.

## The manifest

`only3d-generator.json`, in the script's folder, names the parameters and what the script runs
on, so nothing has to be read out of the code. `vase/` and `lamp/` are the examples; both are
built into only3d (as text, a few kB).

```json
{
  "only3d_generator": 1,
  "id": "vase",
  "name": "Vase",
  "version": "1.0.0",
  "description": "…",
  "author": "…", "license": "…", "homepage": "…",
  "run": {
    "kind": "python",
    "script": "vase.py",
    "python": "3.12",
    "requires": ["build123d==0.14.0"],
    "exclude_newer": "2026-12-05T00:00:00Z"
  },
  "params": [
    {"name": "height", "caption": "Height (mm)", "group": "Size", "type": "number", "default": 140, "min": 40, "max": 300, "step": 1},
    {"name": "socket", "type": "choice", "default": "E27", "options": ["E27", "E14"]}
  ],
  "outputs": [{"name": "vase", "description": "…"}]
}
```

- `id`: lower-case letters, digits, `-` and `_`.
- `run.kind`: how it runs. Format 1 has one kind, `python`. `requires` must pin every package
  (`==`); `exclude_newer` pins what those pull in.
- `params[].type`: `number`, `integer`, `boolean`, `string` or `choice`. Each `name` is a
  top-level variable of the script, which keeps its own default so it still runs on its own.
- `outputs` describes what a run gives back, for people and agents reading the list.

The format is internal for now: we write the manifests, and it may still change. Fields this
version doesn't know are ignored; a `run.kind` it doesn't know is refused by name.

## Room left for later

These are not read yet. They are written down so that format 1 doesn't rule them out.

- **`run.kind: "page"`**: a browser tool served locally from a pinned copy, with a "Send to
  only3d" button.
- **`run.kind: "service"`**: a model that only3d doesn't host, such as picture-to-3D for busts,
  reached through the user's own API key or a model server on their machine. It needs, beside
  the `run` block (`endpoint`, where the key is kept, what is uploaded):
  - a `params[].type: "image"` for picture input;
  - consent each time something leaves the machine, shown with what is sent and where, in
    the same approval window that adding a generator uses;
  - an `after` list of steps on the result (`repair`, `base`, `size`), since such meshes come
    back open, unscaled and without a flat bottom;
  - a result that is kept with the project, because a run costs money and isn't repeatable,
    unlike a script's, which is run again from its values.
