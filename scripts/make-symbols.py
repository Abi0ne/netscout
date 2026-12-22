#!/usr/bin/env python3
"""Draw the Linux app's symbolic icons: linux/data/icons/symbolic/*.svg.

    scripts/make-symbols.py        # needs python3-shapely

One for each symbol of the macOS app, with the same subject. They are drawn
here from scratch: Apple's SF Symbols may not be used on other systems.

GTK recolours a symbolic icon by filling its shapes, strokes included, so
every line is turned into the outline of its stroke: one filled path per icon.
"""
import math
from pathlib import Path

from shapely import affinity
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union

OUT = Path(__file__).resolve().parent.parent / "linux/data/icons/symbolic"
W = 1.35  # line width, on a 16 x 16 canvas


def line(*pts, w=W):
    return LineString(pts).buffer(w / 2, quad_segs=6)


def dot(x, y, r):
    return Point(x, y).buffer(r, quad_segs=12)


def ring(x, y, r, w=W):
    return dot(x, y, r + w / 2) - dot(x, y, r - w / 2)


def arc_pts(x, y, r, a, b, ry=None):
    """Points from angle a to b, degrees clockwise from the right."""
    n = max(4, int(abs(b - a) / 6))
    return [
        (x + r * math.cos(math.radians(a + (b - a) * i / n)),
         y + (ry or r) * math.sin(math.radians(a + (b - a) * i / n)))
        for i in range(n + 1)
    ]


def arc(x, y, r, a, b, w=W, ry=None):
    return line(*arc_pts(x, y, r, a, b, ry), w=w)


def rrect(x0, y0, x1, y1, r):
    return box(x0 + r, y0 + r, x1 - r, y1 - r).buffer(r, quad_segs=8)


def frame(x0, y0, x1, y1, r, w=W):
    """A rounded rectangle's line, centred on the given edges."""
    h = w / 2
    return rrect(x0 - h, y0 - h, x1 + h, y1 + h, r + h) - rrect(x0 + h, y0 + h, x1 - h, y1 - h, max(r - h, 0.01))


def poly(*pts, r=0.0):
    p = Polygon(pts)
    return p.buffer(-r).buffer(r, quad_segs=6) if r else p


def arrow(x0, y0, x1, y1, head=2.7, w=W):
    a = math.atan2(y1 - y0, x1 - x0)
    tips = [(x1 - head * math.cos(a + s), y1 - head * math.sin(a + s)) for s in (0.75, -0.75)]
    return line((x0, y0), (x1, y1), w=w) | line(tips[0], (x1, y1), tips[1], w=w)


def turn(shape, deg, x=8, y=8):
    return affinity.rotate(shape, deg, origin=(x, y))


def flip(shape):
    return affinity.scale(shape, -1, 1, origin=(8, 8))


def question(x, y, s=1.0, w=W):
    hook = arc_pts(x, y - 1.55 * s, 1.75 * s, 180, 395)
    return line(*hook, (x, y + 0.55 * s), (x, y + 1.0 * s), w=w) | dot(x, y + 3.0 * s, 0.62 * w)


def wifi(x, y, radii, w=W, spread=45):
    out = [arc(x, y, r, 270 - spread, 270 + spread, w) for r in radii]
    return unary_union(out)


def pencil(s=1.0, x=8, y=8):
    body = frame(6.6, 1.2, 9.4, 11.0, 0.5) | poly((5.95, 11.2), (10.05, 11.2), (8, 15.2), r=0.25) | line((6.6, 3.7), (9.4, 3.7), w=1.0)
    return affinity.translate(affinity.scale(turn(body, 45), s, s, origin=(8, 8)), x - 8, y - 8)


def power(s=1.0, w=W):
    p = arc(8, 8.7, 5.4 * s, -55, 235, w) | line((8, 8.7 - 6.9 * s), (8, 8.7 - 0.9 * s), w=w)
    return p


def check(s=1.0, w=W):
    return line((8 - 3.1 * s, 8.3), (8 - 0.9 * s, 8.3 + 2.4 * s), (8 + 3.1 * s, 8.3 - 2.8 * s), w=w)


def handset():
    a = arc(14.2, 1.8, 9.6, 105, 165, w=2.5)
    ends = turn(rrect(1.6, 2.0, 5.9, 5.6, 1.2), -14, 3.7, 3.8) | turn(rrect(10.4, 10.1, 14.0, 14.4, 1.2), 14, 12.2, 12.2)
    solid = (a | ends).buffer(0.35).buffer(-0.35)
    return solid


def clockwise():
    ring_ = arc(8, 8.4, 5.6, -20, 275)
    return ring_ | poly((7.6, 0.4), (7.6, 5.2), (11.4, 2.8), r=0.3)


def tag_shape():
    return poly((1.3, 1.3), (7.6, 1.3), (14.9, 8.6), (8.6, 14.9), (1.3, 7.6), r=0.9)


DISC = dot(8, 8, 7.1)
CIRCLE = ring(8, 8, 6.5)
TRIANGLE = poly((8, 0.9), (15.6, 14.6), (0.4, 14.6), r=1.1)
TRAY = line((5.4, 6.0), (3.6, 6.0), *arc_pts(3.9, 7.3, 1.3, 270, 180), *arc_pts(3.9, 13.2, 1.3, 180, 90),
            *arc_pts(12.1, 13.2, 1.3, 90, 0), *arc_pts(12.1, 7.3, 1.3, 0, -90), (10.6, 6.0))
SCREEN = frame(1.3, 2.4, 14.7, 11.0, 1.4)
SIDEBAR = frame(1.2, 2.7, 14.8, 13.3, 2.0) | line((6.0, 2.7), (6.0, 13.3), w=1.2) | unary_union(
    [line((2.95, y), (4.25, y), w=0.95) for y in (5.2, 7.0, 8.8)])

ICONS = {
    # The title bar.
    "radiowaves": unary_union([dot(8, 8, 1.55)] + [
        arc(8, 8, r, a - 43, a + 43) for r in (4.0, 6.9) for a in (0, 180)]),
    "archivebox": frame(1.4, 2.6, 14.6, 5.8, 0.9)
    | line((2.4, 5.8), *arc_pts(4.2, 11.9, 1.8, 180, 90), *arc_pts(11.8, 11.9, 1.8, 90, 0), (13.6, 5.8))
    | line((6.1, 8.7), (9.9, 8.7)),
    "sidebar-left": SIDEBAR,
    "sidebar-right": flip(SIDEBAR),
    "switch": frame(2.9, 2.6, 13.1, 8.6, 1.2) | line((8, 8.6), (8, 13.2)) | line((1.2, 13.2), (14.8, 13.2)),
    "compare": arrow(1.6, 5.0, 14.4, 5.0) | arrow(14.4, 11.0, 1.6, 11.0),
    "import": TRAY | arrow(8, 0.9, 8, 10.4),
    "export": TRAY | arrow(8, 10.4, 8, 0.9),
    "menu": unary_union([line((2, y), (14, y)) for y in (4, 8, 12)]),
    # Scan panel and sidebar.
    "grid": unary_union([frame(x, y, x + 4.6, y + 4.6, 1.0) for x in (1.9, 9.5) for y in (1.9, 9.5)]),
    "tag": (tag_shape() - tag_shape().buffer(-W)) | dot(4.9, 4.9, 1.05),
    "tag-fill": tag_shape() - dot(4.9, 4.9, 1.25),
    "cable": line((5.6, 1.3), (5.6, 4.4)) | line((10.4, 1.3), (10.4, 4.4)) | frame(3.6, 4.4, 12.4, 7.0, 0.5)
    | line((4.4, 7.0), *arc_pts(6.4, 9.0, 2.0, 180, 90), *arc_pts(9.6, 9.0, 2.0, 90, 0), (11.6, 7.0))
    | line((8, 11.0), (8, 14.8), w=1.7),
    "play": poly((3.4, 1.3), (14.4, 8), (3.4, 14.7), r=0.9),
    "stop": rrect(2.3, 2.3, 13.7, 13.7, 1.8),
    "refresh": clockwise(),
    "reset": flip(clockwise()),
    "pencil": pencil(),
    "pencil-slash": (pencil() - line((1.6, 1.6), (14.4, 14.4), w=3.6)) | line((1.6, 1.6), (14.4, 14.4)),
    "search": ring(6.6, 6.6, 4.9) | line((10.3, 10.3), (14.4, 14.4), w=1.7),
    "scope": ring(8, 8, 5.3) | unary_union([turn(line((8, 0.9), (8, 5.4)), a) for a in (0, 90, 180, 270)]),
    "power": power(),
    # Marks.
    "check-circle": CIRCLE | check(),
    "check-circle-fill": DISC - check(w=1.6),
    "plus-circle-fill": DISC - line((8, 4.4), (8, 11.6), w=1.6) - line((4.4, 8), (11.6, 8), w=1.6),
    "arrow-down-circle-fill": DISC - line((8, 4.2), (8, 11.4), w=1.6) - line((4.9, 8.5), (8, 11.6), (11.1, 8.5), w=1.6),
    "power-circle": CIRCLE | power(0.55, 1.2),
    "power-circle-fill": DISC - power(0.6, 1.4),
    "pencil-circle-fill": DISC - pencil(0.62),
    "warning-fill": TRIANGLE - line((8, 5.4), (8, 9.4), w=1.7) - dot(8, 12.0, 1.0),
    "question-circle": CIRCLE | question(8, 7.4, 0.95, 1.3),
    "info-circle": CIRCLE | dot(8, 4.7, 0.95) | line((6.7, 7.2), (8.2, 7.2), (8.2, 11.4), w=1.25) | line((6.6, 11.4), (9.8, 11.4), w=1.25),
    "swap": arrow(1.4, 5.0, 12.2, 5.0, 0.01) | poly((10.6, 2.2), (15.2, 5.0), (10.6, 7.8), r=0.3)
    | arrow(14.6, 11.0, 3.8, 11.0, 0.01) | poly((5.4, 8.2), (0.8, 11.0), (5.4, 13.8), r=0.3),
    "external-link": frame(1.7, 1.7, 14.3, 14.3, 2.0) | arrow(5.4, 10.6, 10.8, 5.2, 0.01)
    | line((6.2, 5.0), (11.0, 5.0), (11.0, 9.8)),
    # Help and preferences.
    "table": frame(1.3, 2.4, 14.7, 13.6, 1.5) | line((1.3, 6.1), (14.7, 6.1), w=1.15)
    | line((1.3, 9.8), (14.7, 9.8), w=1.15) | line((6.0, 2.4), (6.0, 13.6), w=1.15) | line((10.4, 2.4), (10.4, 13.6), w=1.15),
    "terminal": frame(1.3, 2.4, 14.7, 13.6, 1.8) | line((4.1, 5.4), (6.6, 7.4), (4.1, 9.4), w=1.25) | line((7.8, 9.8), (11.0, 9.8), w=1.25),
    "keyboard": frame(0.9, 3.8, 15.1, 12.2, 1.5) | unary_union(
        [dot(x, y, 0.62) for y in (6.4, 8.2) for x in (3.4, 5.7, 8.0, 10.3, 12.6)]) | line((5.2, 10.1), (10.8, 10.1), w=1.1),
    "gear": (dot(8, 8, 5.2) | unary_union([turn(rrect(6.7, 0.9, 9.3, 4.2, 0.6), a) for a in range(0, 360, 45)])) - dot(8, 8, 3.9)
    | ring(8, 8, 1.6, 1.2),
    "puzzle": (lambda s: s - s.buffer(-W))(
        (rrect(1.4, 4.6, 11.4, 14.6, 1.0) | dot(6.4, 3.4, 2.1) | dot(12.6, 9.6, 2.1)) - dot(2.3, 9.6, 1.55)),
    "lightbulb": arc(8, 6.2, 4.6, 130, 410) | line((5.05, 9.7), (6.0, 11.4), (10.0, 11.4), (10.95, 9.7)) | line((6.4, 13.2), (9.6, 13.2), w=1.1)
    | line((7.2, 14.9), (8.8, 14.9), w=1.1),
    # Kinds of device.
    "router": frame(1.4, 9.4, 14.6, 14.0, 1.3) | dot(4.2, 11.7, 0.8) | dot(6.8, 11.7, 0.8)
    | dot(11.2, 7.2, 0.85) | wifi(11.2, 7.2, (2.5, 4.9), 1.2, 42),
    "globe": ring(8, 8, 6.5) | arc(8, 8, 2.9, 0, 360, 1.1, ry=6.5) | line((8, 1.5), (8, 14.5), w=1.1)
    | line((1.5, 8), (14.5, 8), w=1.1) | (ring(8, -1.7, 6.9, 1.1) & dot(8, 8, 6.5)) | (ring(8, 17.7, 6.9, 1.1) & dot(8, 8, 6.5)),
    "desktop": frame(1.3, 1.7, 14.7, 10.9, 1.4) | line((1.3, 8.6), (14.7, 8.6), w=1.1) | line((6.6, 10.9), (6.2, 14.0)) | line((9.4, 10.9), (9.8, 14.0))
    | line((4.9, 14.3), (11.1, 14.3)),
    "laptop": frame(2.9, 3.0, 13.1, 10.4, 1.2) | line((1.1, 12.7), (14.9, 12.7), w=1.6),
    "server": unary_union([frame(1.7, y, 14.3, y + 3.5, 0.9) | dot(4.2, y + 1.75, 0.7) | line((8.4, y + 1.75), (11.9, y + 1.75), w=1.0)
                           for y in (1.3, 6.25, 11.2)]),
    "phone": frame(4.2, 1.0, 11.8, 15.0, 1.9) | line((7.0, 2.9), (9.0, 2.9), w=1.1),
    "tablet": frame(2.6, 1.0, 13.4, 15.0, 1.7) | line((6.4, 13.1), (9.6, 13.1), w=0.9),
    "printer": line((4.2, 5.2), (4.2, 1.6), (11.8, 1.6), (11.8, 5.2))
    | line((4.0, 11.4), (2.7, 11.4), *arc_pts(2.6, 10.1, 1.2, 90, 180), *arc_pts(2.6, 6.5, 1.2, 180, 270),
           *arc_pts(13.4, 6.5, 1.2, 270, 360), *arc_pts(13.4, 10.1, 1.2, 0, 90), (12.0, 11.4))
    | frame(4.2, 9.0, 11.8, 14.5, 0.4) | dot(12.2, 7.4, 0.7),
    "camera": ring(8, 6.6, 5.3) | ring(8, 6.6, 2.2, 1.2) | line((8, 11.9), (8, 13.4)) | line((4.4, 14.4), (11.6, 14.4)),
    "video": frame(1.1, 3.8, 10.4, 12.2, 1.7) | poly((11.7, 7.0), (15.3, 4.4), (15.3, 11.6), (11.7, 9.0), r=0.35),
    "drives": frame(1.7, 1.9, 14.3, 7.9, 1.5) | line((4.4, 5.9), (8.4, 5.9), w=1.1) | dot(11.6, 5.8, 0.8)
    | line((8, 7.9), (8, 11.8)) | line((1.2, 13.4), (5.8, 13.4)) | line((10.2, 13.4), (14.8, 13.4)) | ring(8, 13.4, 1.4, 1.2),
    "tv": SCREEN | line((4.8, 13.9), (11.2, 13.9)),
    "gamepad": (lambda s: (s - s.buffer(-W)) | line((3.6, 7.2), (6.6, 7.2), w=1.1) | line((5.1, 5.7), (5.1, 8.7), w=1.1)
                | dot(10.1, 8.0, 0.8) | dot(11.8, 6.4, 0.8))(
        (rrect(1.6, 3.3, 14.4, 10.3, 3.3) | poly((1.7, 6.0), (5.8, 9.9), (3.6, 13.6), (0.9, 13.2), r=0.9)
         | poly((14.3, 6.0), (10.2, 9.9), (12.4, 13.6), (15.1, 13.2), r=0.9)).buffer(0.5).buffer(-0.5)),
    "handset": handset(),
    "speaker": frame(3.2, 1.0, 12.8, 15.0, 1.6) | ring(8, 10.2, 2.7, 1.25) | dot(8, 10.2, 0.8) | ring(8, 4.4, 1.0, 1.1),
    "sensor": frame(4.6, 1.4, 11.4, 14.6, 1.6) | dot(8, 5.0, 1.2) | line((2.0, 4.6), (2.0, 11.4), w=1.15) | line((14.0, 4.6), (14.0, 11.4), w=1.15),
    "circle-dashed": unary_union([arc(8, 8, 6.4, a, a + 24) for a in range(0, 360, 45)]),
    "wifi": dot(8, 12.6, 1.35) | wifi(8, 12.6, (4.2, 7.3, 10.4)),
}


def ring_path(coords):
    pts = [f"{x:.2f}".rstrip("0").rstrip(".") + " " + f"{y:.2f}".rstrip("0").rstrip(".") for x, y in coords[:-1]]
    return "M" + "L".join(pts) + "z"


def svg(shape):
    shape = shape.simplify(0.012)
    parts = [shape] if shape.geom_type == "Polygon" else [g for g in shape.geoms if g.geom_type == "Polygon"]
    d = "".join(ring_path(list(r.coords)) for p in parts for r in (p.exterior, *p.interiors))
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">'
            f'<path fill="#222" fill-rule="evenodd" d="{d}"/></svg>\n')


if __name__ == "__main__":
    OUT.mkdir(parents=True, exist_ok=True)
    for name, shape in ICONS.items():
        x0, y0, x1, y1 = shape.bounds
        assert min(x0, y0) >= -0.05 and max(x1, y1) <= 16.05, f"{name} leaves the canvas: {shape.bounds}"
        (OUT / f"netscout-{name}-symbolic.svg").write_text(svg(shape))
    print(f"{len(ICONS)} icons in {OUT}")
