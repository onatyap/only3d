# A table lamp in two prints: a base that holds a standard lamp holder (printed upside down), and
# a shade that slips over it. For LED bulbs only: PLA softens near a hot bulb.
# Runs in only3d (generate {"tool": "lamp"}) and on its own in any build123d viewer.
from math import cos, pi

from build123d import *
from ocp_vscode import show

# [Lamp holder]
# Lamp holder thread: E27 needs a 40 mm hole, E14 a 28.5 mm one
socket = "E27"  # [E27, E14]
# Cable diameter (mm): sets the cable slot in the base
cable = 7.0  # [3:0.5:12]

# [Base]
# Base diameter (mm)
base_diameter = 110.0  # [60:240]
# Base height (mm)
base_height = 32.0  # [20:120]

# [Shade]
# Shade height (mm)
shade_height = 170.0  # [60:320]
# Diameter at the widest point (mm)
shade_belly = 150.0  # [60:320]
# Diameter of the opening at the top (mm)
shade_top = 80.0  # [30:320]
# Shade wall (mm): 0.8 glows with a white filament, thicker hides the bulb
shade_wall = 0.8  # [0.4:0.1:3]

# [Fit]
# Gap between base and shade (mm)
fit = 0.25  # [0:0.05:0.8]

_HOLE = {"E27": 40.0, "E14": 28.5}[socket]
_PLATE = 3.0  # the lamp holder's ring clamps a plate this thick
_SHELL = 3.0  # base wall
_FOOT_H = 6.0  # the shade's foot ring, which slips over the base's collar
_FOOT_W = 2.4
_FOOT_CUT = _FOOT_W - 0.6
_SECTIONS = 24

if base_diameter < _HOLE + 30:
    raise ValueError(f"base_diameter must be at least {_HOLE + 30:g} mm for an {socket} holder")

_base_r = base_diameter / 2
_collar_r = _base_r - _FOOT_W - fit

_step = _base_r - _collar_r
_STEEP = 1.25  # rise over run of the step: a little steeper than 45°, so it prints cleanly
_inner_r = _collar_r - _SHELL
_top = _FOOT_H + _step * _STEEP + base_height

# the base, upside down as it prints: the plate that holds the lamp holder lies on the bed, the
# collar the shade slips over comes first, then a sloped step out to the drum, so nothing overhangs
with BuildPart() as _base:
    with BuildSketch(Plane.XZ):
        Polygon(
            (_HOLE / 2, 0),
            (_collar_r, 0),
            (_collar_r, _FOOT_H),
            (_base_r, _FOOT_H + _step * _STEEP),
            (_base_r, _top),
            (_inner_r, _top),
            (_inner_r, _PLATE),
            (_HOLE / 2, _PLATE),
            align=None,
        )
    revolve(axis=Axis.Z)
    # the cable slot, through the rim that stands on the table
    with Locations((_inner_r - 1, 0, _top - cable)):
        Box(_base_r - _inner_r + 2, cable, cable + 1, align=(Align.MIN, Align.CENTER, Align.MIN), mode=Mode.SUBTRACT)
base = _base.part
base.label = "base"
base.color = Color("#2B2B2B")


def _smooth(a, b, t):
    return a + (b - a) * (1 - cos(pi * min(max(t, 0.0), 1.0))) / 2


def _shade_r(z):
    """Outer radius of the shade at height z above its foot."""
    t = z / shade_height
    if t < 0.45:
        return _smooth(base_diameter, shade_belly, t / 0.45) / 2
    return _smooth(shade_belly, shade_top, (t - 0.45) / 0.55) / 2


# the shade: a thin wall turned around Z, on a thicker foot ring
_zs = [shade_height * k / _SECTIONS for k in range(_SECTIONS + 1)]
_outer = [(_shade_r(z), _FOOT_H + z) for z in _zs]
_inner = [(r - shade_wall, z) for r, z in _outer]
with BuildPart() as _shade:
    with BuildSketch(Plane.XZ):
        with BuildLine():
            Spline(*_outer)
            Line(_outer[-1], _inner[-1])
            Spline(*reversed(_inner))
            # the foot ring, its inner edge cut to sit on the base's step
            Polyline(_inner[0], (_base_r - _FOOT_W, _FOOT_H), (_base_r - _FOOT_W, _FOOT_CUT * _STEEP), (_base_r - _FOOT_W + _FOOT_CUT, 0), (_base_r, 0), _outer[0])
        make_face()
    revolve(axis=Axis.Z)
# beside the base, both resting on the plate
shade = Pos(_base_r + max(shade_belly, base_diameter, shade_top) / 2 + 12, 0, 0) * _shade.part
shade.label = "shade"
shade.color = Color("#F4F1E8")

show(base, shade)
