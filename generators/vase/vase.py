# A vase: a smooth profile through foot, belly, neck and lip, round or with flat sides and a twist.
# Runs in only3d (generate {"tool": "vase"}) and on its own in any build123d viewer.
from math import cos, pi

from build123d import *
from ocp_vscode import show

# [Size]
# Height (mm)
height = 140.0  # [40:300]
# Diameter at the foot (mm)
foot_diameter = 55.0  # [20:200]
# Diameter at the widest point (mm)
belly_diameter = 95.0  # [20:250]
# How far up the widest point sits (0 = foot, 1 = lip)
belly_position = 0.38  # [0.15:0.01:0.7]
# Diameter at the narrowest point of the neck (mm)
neck_diameter = 48.0  # [15:200]
# Diameter at the lip (mm)
lip_diameter = 62.0  # [15:250]

# [Walls]
# Wall thickness (mm); 0 makes a solid body to print in vase mode
wall = 2.0  # [0:0.1:6]
# Thickness of the bottom (mm)
floor = 2.4  # [0.6:0.2:8]

# [Style]
# Flat sides; 0 makes it round
sides = 0  # [0:1:16]
# Twist from foot to lip (degrees), for a vase with flat sides
twist = 0.0  # [-180:1:180]

_SECTIONS = 24


def _smooth(a, b, t):
    """From a to b along a half cosine, flat at both ends."""
    return a + (b - a) * (1 - cos(pi * min(max(t, 0.0), 1.0))) / 2


def _radius(t):
    """Outer radius at height fraction t: foot, belly, neck, lip."""
    neck_at = belly_position + (1 - belly_position) * 0.72
    if t <= belly_position:
        return _smooth(foot_diameter, belly_diameter, t / belly_position) / 2
    if t <= neck_at:
        return _smooth(belly_diameter, neck_diameter, (t - belly_position) / (neck_at - belly_position)) / 2
    return _smooth(neck_diameter, lip_diameter, (t - neck_at) / (1 - neck_at)) / 2


def _round_body(z0, inset):
    """The profile from z0 to the top, pulled in by `inset`, turned around Z."""
    pts = [(max(_radius(z / height) - inset, 0.5), z) for z in [z0 + (height - z0) * k / _SECTIONS for k in range(_SECTIONS + 1)]]
    with BuildPart() as body:
        with BuildSketch(Plane.XZ):
            with BuildLine():
                Spline(*pts)
                Polyline(pts[-1], (0, height), (0, z0), pts[0])
            make_face()
        revolve(axis=Axis.Z)
    return body.part


def _sided_body(z0, inset):
    """Polygon sections from z0 to the top, pulled in by `inset`, each turned a little more."""
    # the inset is measured on the flats, so the corner radius shrinks by more
    corner = inset / cos(pi / sides)
    sections = []
    for k in range(_SECTIONS + 1):
        z = z0 + (height - z0) * k / _SECTIONS
        r = max(_radius(z / height) - corner, 0.5)
        sections.append(Pos(0, 0, z) * Rot(0, 0, twist * z / height) * RegularPolygon(r, sides))
    return loft(sections, ruled=True)


_make = _sided_body if sides >= 3 else _round_body
vase = _make(0.0, 0.0)
if wall > 0:
    if wall * 2 >= min(foot_diameter, neck_diameter, lip_diameter) - 2:
        raise ValueError("wall is too thick for the narrowest diameter")
    vase = vase - _make(min(floor, height - 1), wall)
vase.label = "vase"
show(vase)
