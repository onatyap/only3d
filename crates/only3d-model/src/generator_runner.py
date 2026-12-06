# only3d generator runner. only3d starts this file with a Python that has the script's packages:
#
#   runner.py describe <script>                      parameters of a script, as JSON on stdout
#   runner.py run <script> <params.json> <out dir>   run it, write one STL per result + outputs.json
#
# A script is ordinary CadQuery or build123d (or any Python that makes a mesh):
#   - Parameters are its top-level assignments of a number, True/False or text, as in CQ-editor
#     and cq-cli. A comment above one is its caption; a trailing comment gives its range, as in
#     OpenSCAD's customizer: `# [10:200]`, `# [10:0.5:200]` or `# [round, square]`.
#   - Results are what it shows: `show_object(x, name=..., options={"color": ...})` (CadQuery) or
#     `show(a, b, names=[...], colors=[...])` from ocp_vscode (build123d). A script that shows
#     nothing gives its `result`, else the last shape it assigned at the top level.
import ast
import json
import os
import struct
import sys
import tokenize
import traceback
import types

TOLERANCE = 0.03  # mm
ANGULAR = 0.2  # rad


def literal(node):
    """(True, value) when `node` is a number, bool or str literal."""
    if isinstance(node, ast.Constant) and isinstance(node.value, (bool, int, float, str)):
        return True, node.value
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, (ast.USub, ast.UAdd)):
        ok, v = literal(node.operand)
        if ok and isinstance(v, (int, float)) and not isinstance(v, bool):
            return True, -v if isinstance(node.op, ast.USub) else v
    return False, None


def top_assignments(tree):
    """name -> (statement, value) for the first top-level `name = literal` of each name."""
    out = {}
    for st in tree.body:
        target = None
        if isinstance(st, ast.Assign) and len(st.targets) == 1 and isinstance(st.targets[0], ast.Name):
            target, value = st.targets[0].id, st.value
        elif isinstance(st, ast.AnnAssign) and isinstance(st.target, ast.Name) and st.value is not None:
            target, value = st.target.id, st.value
        if target is None or target.startswith("_") or target in out:
            continue
        ok, v = literal(value)
        if ok:
            out[target] = (st, v)
    return out


def number(text):
    try:
        return float(text)
    except ValueError:
        return None


def parse_range(comment):
    """min/max/step or options from a trailing `# [..]` comment; the rest is a caption."""
    info = {}
    text = comment.lstrip("#").strip()
    if text.startswith("[") and "]" in text:
        inner, rest = text[1:].split("]", 1)
        nums = [number(p.strip()) for p in inner.split(":")]
        if len(nums) in (2, 3) and all(n is not None for n in nums):
            info["min"], info["max"] = nums[0], nums[-1]
            if len(nums) == 3:
                info["step"] = nums[1]
        elif inner.strip():
            opts = []
            for p in inner.split(","):
                p = p.strip()
                n = number(p)
                opts.append(p.strip("\"'") if n is None else (int(n) if n == int(n) else n))
            info["options"] = opts
        text = rest.strip()
    if text:
        info["caption"] = text
    return info


def describe(path):
    with open(path, "rb") as f:
        source = f.read()
    tree = ast.parse(source, filename=path)
    comments = {}  # line -> (text, alone on its line)
    with open(path, "rb") as f:
        for tok in tokenize.tokenize(f.readline):
            if tok.type == tokenize.COMMENT:
                comments[tok.start[0]] = (tok.string, tok.line.strip().startswith("#"))
    params = []
    group = "Parameters"
    seen_line = 0
    for name, (st, v) in sorted(top_assignments(tree).items(), key=lambda kv: kv[1][0].lineno):
        # a `# [Group]` comment line on its own, between parameters, starts a group
        for ln in range(seen_line + 1, st.lineno):
            c = comments.get(ln)
            if c and c[1]:
                t = c[0].lstrip("#").strip()
                if t.startswith("[") and t.endswith("]") and ":" not in t and "," not in t:
                    group = t[1:-1].strip() or group
        seen_line = st.end_lineno or st.lineno
        kind = "boolean" if isinstance(v, bool) else "integer" if isinstance(v, int) else "number" if isinstance(v, float) else "string"
        p = {"name": name, "type": kind, "default": v, "group": group}
        trailing = comments.get(st.end_lineno or st.lineno)
        if trailing and not trailing[1]:
            p.update(parse_range(trailing[0]))
        above = comments.get(st.lineno - 1)
        if above and above[1] and "caption" not in p:
            t = above[0].lstrip("#").strip()
            if t and not (t.startswith("[") and t.endswith("]")) and not t.startswith("///"):
                p["caption"] = t
        if "options" in p and kind != "string":
            # a number's choices are numbers
            p["options"] = [o for o in p["options"] if not isinstance(o, str)]
            if not p["options"]:
                del p["options"]
        params.append(p)
    return {"params": params}


def coerce(name, old, new):
    if isinstance(old, bool):
        if isinstance(new, bool):
            return new
    elif isinstance(old, int):
        if isinstance(new, (int, float)) and not isinstance(new, bool):
            return int(new) if float(new).is_integer() else float(new)
    elif isinstance(old, float):
        if isinstance(new, (int, float)) and not isinstance(new, bool):
            return float(new)
    elif isinstance(old, str):
        if isinstance(new, str):
            return new
        if isinstance(new, (int, float)) and not isinstance(new, bool):
            return str(new)
    raise SystemExit(f"parameter {name}: expected {type(old).__name__}, got {json.dumps(new)}")


class Collector:
    def __init__(self):
        self.shown = []  # (object, name, colour)

    def show_object(self, obj, name=None, options=None, **_):
        colour = (options or {}).get("color")
        self.shown.append((obj, name, colour))
        return obj

    def show(self, *objs, names=None, colors=None, **_):
        for k, o in enumerate(objs):
            n = names[k] if names and k < len(names) else None
            c = colors[k] if colors and k < len(colors) else None
            self.shown.append((o, n, c))

    def debug(self, *_, **__):
        pass


def stub_viewers(col):
    """`ocp_vscode` (the build123d and CadQuery viewer) as a module that collects what is shown."""

    class Viewer(types.ModuleType):
        def __getattr__(self, name):
            if name.startswith("__"):
                raise AttributeError(name)
            return lambda *a, **k: None

    m = Viewer("ocp_vscode")
    m.show = col.show
    m.show_object = col.show_object
    m.show_all = lambda *a, **k: None
    m.__all__ = ["show", "show_object", "show_all", "set_port", "set_defaults", "Camera"]
    m.Camera = types.SimpleNamespace(RESET="reset", CENTER="center", KEEP="keep")
    sys.modules["ocp_vscode"] = m


def hex_colour(c):
    """'#RRGGBB' for a colour given as text, a tuple of floats/ints, or a library's Color."""
    if c is None:
        return None
    try:
        if isinstance(c, str):
            t = c.strip()
            if t.startswith("#") and len(t) in (7, 9):
                int(t[1:7], 16)
                return "#" + t[1:7].upper()
            for mod, make in (("build123d", lambda m: tuple(m.Color(t))), ("cadquery", lambda m: m.Color(t).toTuple())):
                if mod in sys.modules:
                    try:
                        return hex_colour(tuple(make(sys.modules[mod]))[:3])
                    except Exception:
                        pass
            return None
        if hasattr(c, "toTuple"):
            c = c.toTuple()
        vals = [float(x) for x in list(c)[:3]]
        if len(vals) < 3:
            return None
        if all(v <= 1.0 for v in vals):
            vals = [v * 255.0 for v in vals]
        return "#" + "".join(f"{max(0, min(255, round(v))):02X}" for v in vals)
    except Exception:
        return None


def is_shape(o):
    """Something this runner can turn into a mesh."""
    if o is None or isinstance(o, (str, bytes, int, float, bool, types.ModuleType, type)) or callable(o):
        return False
    mod = type(o).__module__ or ""
    if mod.startswith("build123d"):
        return hasattr(o, "tessellate") or hasattr(o, "part") or hasattr(o, "sketch")
    if mod.startswith("cadquery"):
        return type(o).__name__ in ("Workplane", "Assembly") or hasattr(o, "tessellate")
    return hasattr(o, "vertices") and hasattr(o, "faces") and not mod.startswith("OCP")


def tess(shape):
    """Vertices and triangles of a CadQuery or build123d shape, within TOLERANCE mm of it.

    Both libraries' own `tessellate` take the tolerance relative to the size of each edge, which
    on a 150 mm lampshade is off by more than half a millimetre; OpenCascade is asked directly."""
    from OCP.BRep import BRep_Tool
    from OCP.BRepMesh import BRepMesh_IncrementalMesh
    from OCP.TopAbs import TopAbs_FACE, TopAbs_REVERSED
    from OCP.TopExp import TopExp_Explorer
    from OCP.TopLoc import TopLoc_Location
    from OCP.TopoDS import TopoDS

    # static methods end in _s in older OCP (CadQuery's) and not in newer (build123d's)
    as_face = getattr(TopoDS, "Face_s", None) or TopoDS.Face
    triangulation = getattr(BRep_Tool, "Triangulation_s", None) or BRep_Tool.Triangulation
    solid = shape.wrapped
    BRepMesh_IncrementalMesh(solid, TOLERANCE, False, ANGULAR, True)
    verts, tris = [], []
    faces = TopExp_Explorer(solid, TopAbs_FACE)
    while faces.More():
        face = as_face(faces.Current())
        loc = TopLoc_Location()
        tri = triangulation(face, loc)
        if tri is not None:
            move = loc.Transformation()
            first = len(verts)
            for k in range(1, tri.NbNodes() + 1):
                p = tri.Node(k).Transformed(move)
                verts.append((p.X(), p.Y(), p.Z()))
            flip = face.Orientation() == TopAbs_REVERSED
            for k in range(1, tri.NbTriangles() + 1):
                a, b, c = tri.Triangle(k).Get()
                tris.append((first + a - 1, first + c - 1, first + b - 1) if flip else (first + a - 1, first + b - 1, first + c - 1))
        faces.Next()
    return verts, tris


def meshes(obj, name, colour):
    """[(name, colour, vertices, triangles)] for one shown object."""
    mod = type(obj).__module__ or ""
    if isinstance(obj, (list, tuple)) and not (len(obj) == 2 and not is_shape(obj[0]) and len(obj[0]) and not is_shape(obj[0][0]) and hasattr(obj[0][0], "__len__")):
        out = []
        for k, o in enumerate(obj):
            out += meshes(o, f"{name} {k + 1}" if name else None, colour)
        return out
    if isinstance(obj, (list, tuple)):
        # (vertices, triangles)
        return [(name, colour, [tuple(map(float, v)) for v in obj[0]], [tuple(map(int, t)) for t in obj[1]])]
    if mod.startswith("cadquery"):
        import cadquery as cq

        if isinstance(obj, cq.Assembly):
            out = []

            def walk(a, loc, col):
                loc = loc * a.loc
                col = a.color or col
                shapes = []
                if isinstance(a.obj, cq.Workplane):
                    shapes = [s for s in a.obj.vals() if isinstance(s, cq.Shape)]
                elif isinstance(a.obj, cq.Shape):
                    shapes = [a.obj]
                if shapes:
                    s = cq.Compound.makeCompound(shapes).moved(loc)
                    out.append((a.name, hex_colour(col), *tess(s)))
                for c in a.children:
                    walk(c, loc, col)

            walk(obj, cq.Location(), obj.color)
            if colour:
                out = [(n, hex_colour(colour), v, t) for n, _, v, t in out]
            return out
        if isinstance(obj, cq.Workplane):
            shapes = [s for s in obj.vals() if isinstance(s, cq.Shape)]
            if not shapes:
                raise SystemExit(f"{name or 'the shown Workplane'} holds no solid")
            obj = shapes[0] if len(shapes) == 1 else cq.Compound.makeCompound(shapes)
        return [(name, hex_colour(colour), *tess(obj))]
    if mod.startswith("build123d"):
        for attr in ("part", "sketch", "line"):
            # a builder (BuildPart, ...): what it built
            if hasattr(obj, "_obj_name") and getattr(obj, attr, None) is not None:
                obj = getattr(obj, attr)
                break
        label = getattr(obj, "label", "") or None
        own = getattr(obj, "color", None)
        return [(name or label, hex_colour(colour) or hex_colour(own), *tess(obj))]
    if hasattr(obj, "vertices") and hasattr(obj, "faces"):
        # trimesh and the like
        return [(name, hex_colour(colour), [tuple(map(float, v)) for v in obj.vertices], [tuple(map(int, f)) for f in obj.faces])]
    raise SystemExit(f"can't make a mesh from a {type(obj).__name__}: show a CadQuery or build123d shape, or a mesh with vertices and faces")


def write_stl(path, verts, tris):
    with open(path, "wb") as f:
        f.write(b"only3d generator".ljust(80, b" "))
        f.write(struct.pack("<I", len(tris)))
        for a, b, c in tris:
            p, q, r = verts[a], verts[b], verts[c]
            f.write(struct.pack("<12fH", 0.0, 0.0, 0.0, *p, *q, *r, 0))


def run(path, params_path, out_dir):
    with open(params_path, "r", encoding="utf-8") as f:
        params = json.load(f)
    with open(path, "rb") as f:
        source = f.read()
    tree = ast.parse(source, filename=path)
    decl = top_assignments(tree)
    for k, v in params.items():
        if k not in decl:
            raise SystemExit(f"the script has no top-level parameter '{k}' (it has: {', '.join(decl) or 'none'})")
        st, old = decl[k]
        st.value = ast.copy_location(ast.Constant(coerce(k, old, v)), st.value)
    ast.fix_missing_locations(tree)
    order = []  # top-level names in the order they are assigned
    for st in tree.body:
        for t in getattr(st, "targets", [getattr(st, "target", None)]):
            if isinstance(t, ast.Name):
                order.append(t.id)
        if isinstance(st, ast.With):
            for item in st.items:
                if isinstance(item.optional_vars, ast.Name):
                    order.append(item.optional_vars.id)

    col = Collector()
    stub_viewers(col)
    g = {"__name__": "__main__", "__file__": path, "show_object": col.show_object, "debug": col.debug}
    sys.path.insert(0, os.path.dirname(os.path.abspath(path)))
    sys.argv = [path]
    # the script's own prints go to stderr, so stdout stays ours
    real_out, sys.stdout = sys.stdout, sys.stderr
    try:
        exec(compile(tree, path, "exec"), g)
    except SystemExit:
        raise
    except BaseException as e:
        tb = traceback.extract_tb(e.__traceback__)
        line = next((fr.lineno for fr in reversed(tb) if fr.filename == path), None)
        where = f" (line {line})" if line else ""
        raise SystemExit(f"{type(e).__name__}: {e}{where}")
    finally:
        sys.stdout = real_out

    shown = col.shown
    if not shown:
        if is_shape(g.get("result")):
            shown = [(g["result"], None, None)]
        else:
            last = next((n for n in reversed(order) if not n.startswith("_") and is_shape(g.get(n))), None)
            if last is None:
                raise SystemExit("the script made nothing to show: call show_object(shape) or show(shape), or assign the shape to `result`")
            shown = [(g[last], last, None)]

    outs = []
    for obj, name, colour in shown:
        outs += meshes(obj, name, colour)
    listed = []
    used = set()
    for k, (name, colour, verts, tris) in enumerate(outs):
        if not tris:
            raise SystemExit(f"{name or f'result {k + 1}'} has no faces")
        name = name or (f"part {k + 1}" if len(outs) > 1 else "part")
        base, n = name, 2
        while name in used:
            name = f"{base} {n}"
            n += 1
        used.add(name)
        file = f"{k}.stl"
        write_stl(os.path.join(out_dir, file), verts, tris)
        listed.append({"name": name, "file": file, "color": colour, "triangles": len(tris)})
    with open(os.path.join(out_dir, "outputs.json"), "w", encoding="utf-8") as f:
        json.dump({"outputs": listed}, f)


def main(argv):
    if len(argv) == 3 and argv[1] == "describe":
        json.dump(describe(argv[2]), sys.stdout)
    elif len(argv) == 5 and argv[1] == "run":
        run(argv[2], argv[3], argv[4])
    else:
        raise SystemExit("usage: runner.py describe <script> | run <script> <params.json> <out dir>")


if __name__ == "__main__":
    try:
        main(sys.argv)
    except SystemExit as e:
        if e.code not in (None, 0):
            sys.stderr.write(f"only3d-generator-error: {e.code}\n")
            sys.exit(1)
