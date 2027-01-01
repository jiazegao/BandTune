#!/usr/bin/env python3
"""Draw all icons of the player. Needs nothing but Python.

    python tools/icons.py              writes crates/band-player-core/assets/{icons,app}.bin
                                       and plugin/astrobox/icon.png
    python tools/icons.py FOLDER       writes icon.png for the store and sheet.png to look at

An icon is made of shapes. A shape is a function that tells how far a point is from the shape's
edge, less than zero inside. Where an edge crosses a pixel, 8 x 8 points of the pixel are tested.

icons.bin holds masks: how much of each pixel an icon covers, in 16 steps, two pixels a byte.
Their order and their sizes are the ones in crates/band-player-core/src/icons.rs, which also
knows their colors. app.bin is the mask of the sign on the app's own icon: left, top, width and
height of its box, then the pixels.
"""
import struct
import sys
import zlib
from math import atan2, cos, hypot, pi, radians, sin, sqrt
from pathlib import Path

SAMPLES = 8
ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / 'crates' / 'band-player-core' / 'assets'


# ---- shapes ----

def circle(cx, cy, r):
    return lambda x, y: hypot(x - cx, y - cy) - r


def box(x0, y0, x1, y1, r=0):
    """A rectangle with round corners."""
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    hw, hh = (x1 - x0) / 2 - r, (y1 - y0) / 2 - r

    def far(x, y):
        dx, dy = abs(x - cx) - hw, abs(y - cy) - hh
        return hypot(max(dx, 0), max(dy, 0)) + min(max(dx, dy), 0) - r
    return far


def line(x0, y0, x1, y1, width):
    """A straight stroke with round ends."""
    dx, dy = x1 - x0, y1 - y0
    long2 = dx * dx + dy * dy

    def far(x, y):
        t = min(1, max(0, ((x - x0) * dx + (y - y0) * dy) / long2))
        return hypot(x - x0 - t * dx, y - y0 - t * dy) - width / 2
    return far


def stroke(points, width):
    """A line through all points."""
    return join(*(line(*a, *b, width) for a, b in zip(points, points[1:])))


def bend(cx, cy, r, start, end, steps=8):
    """Points on a part of a circle; 0 degrees is to the right, 90 is down."""
    turns = [radians(start + (end - start) * i / steps) for i in range(steps + 1)]
    return [(cx + r * cos(a), cy + r * sin(a)) for a in turns]


def ellipse(cx, cy, rx, ry, turn=0):
    """`turn` lifts the right side by so many degrees."""
    c, s, small = cos(radians(turn)), sin(radians(turn)), min(rx, ry)

    def far(x, y):
        x, y = x - cx, y - cy
        return (hypot((x * c - y * s) / rx, (x * s + y * c) / ry) - 1) * small
    return far


def polygon(points, r=0):
    """Corners in clockwise order as seen on the screen, every corner less than half a turn.
    `r` rounds them."""
    edges = []
    for (ax, ay), (bx, by) in zip(points, points[1:] + points[:1]):
        long = hypot(bx - ax, by - ay)
        nx, ny = -(by - ay) / long, (bx - ax) / long  # inwards
        edges.append((ax + nx * r, ay + ny * r, bx - ax, by - ay))
    inner = []
    for (ax, ay, adx, ady), (bx, by, bdx, bdy) in zip(edges[-1:] + edges[:-1], edges):
        t = ((bx - ax) * bdy - (by - ay) * bdx) / (adx * bdy - ady * bdx)
        inner.append((ax + t * adx, ay + t * ady))

    def far(x, y):
        best, inside = 1e9, True
        for (ax, ay), (bx, by) in zip(inner, inner[1:] + inner[:1]):
            ex, ey, wx, wy = bx - ax, by - ay, x - ax, y - ay
            t = min(1, max(0, (wx * ex + wy * ey) / (ex * ex + ey * ey)))
            best = min(best, hypot(wx - t * ex, wy - t * ey))
            inside &= ex * wy - ey * wx >= 0
        return (-best if inside else best) - r
    return far


def join(*shapes):
    return lambda x, y: min(shape(x, y) for shape in shapes)


def cut(shape, *holes):
    return lambda x, y: max(shape(x, y), *(-hole(x, y) for hole in holes))


def outline(shape, width):
    """The edge of a shape, drawn on its inner side."""
    return lambda x, y: max(shape(x, y), -shape(x, y) - width)


def move(shape, dx, dy, scale=1):
    return lambda x, y: shape((x - dx) / scale, (y - dy) / scale) * scale


def mirror(shape, size):
    return lambda x, y: shape(size - x, y)


def cover(shape, x, y):
    """How much of the pixel with this left top corner the shape covers."""
    far = shape(x + 0.5, y + 0.5)
    if far >= 0.71:  # half the diagonal of a pixel: no part of it can be inside
        return 0.0
    if far <= -0.71:
        return 1.0
    steps = [(i + 0.5) / SAMPLES for i in range(SAMPLES)]
    return sum(shape(x + dx, y + dy) < 0 for dy in steps for dx in steps) / SAMPLES ** 2


# ---- the icons ----

def next_song():
    return join(polygon([(7, 7), (32, 22), (7, 37)], 3.2), box(31.8, 8.5, 37.2, 35.5, 2.7))


def play(size):
    """Its middle looks right when it is a little to the right of the real one."""
    unit = size / 44
    return polygon([(12.5 * unit, 6 * unit), (38.5 * unit, 22 * unit), (12.5 * unit, 38 * unit)],
                   3.4 * unit)


def pause(size):
    unit = size / 44
    return join(*(box(x * unit, 7.5 * unit, (x + 8.6) * unit, 36.5 * unit, 3 * unit)
                  for x in (10.2, 25.2)))


def heart():
    """Two circles and the tangents that meet below them."""
    r, side, top, tip = 6.9, 5.9, 11.7, 28.3
    far, down = hypot(side, tip - top), tip - top
    lean = atan2(side, down)
    touch = sqrt(far * far - r * r)
    angle = lean + atan2(r, touch)
    tx, ty = touch * sin(angle), tip - touch * cos(angle)
    return join(circle(16 - side, top, r), circle(16 + side, top, r),
                polygon([(16 - tx, ty), (16, top - 3.4), (16 + tx, ty), (16, tip)], 0.9))


def arrow(x, y, turn=1):
    """A head that points to the right, or to the left."""
    corners = [(x, y - 6.2), (x + 7.6 * turn, y), (x, y + 6.2)]
    return polygon(corners if turn > 0 else corners[::-1], 1)


def in_order():
    return join(line(4.4, 16, 17, 16, 3), arrow(15.6, 16), line(27.2, 7.8, 27.2, 24.2, 3))


def loop():
    """Two arrows that run after each other."""
    top = [(5, 15.6), *bend(10, 13.2, 5, 180, 270), (20, 8.2)]
    shape = join(stroke(top, 2.9), arrow(19.6, 8.2))
    return join(shape, lambda x, y: shape(32 - x, 32 - y))


def repeat_one():
    return join(loop(), stroke([(14, 14.2), (16.5, 12.8), (16.5, 19.6)], 2.2))


def shuffle():
    def lane(y0, y1):
        """From the left at y0 to the right at y1, with soft corners."""
        wave = [(t, (1 - cos(pi * t)) / 2) for t in (i / 12 for i in range(13))]
        points = [(4.4, y0), *((7 + 11 * t, y0 + (y1 - y0) * part) for t, part in wave), (20, y1)]
        return stroke(points, 2.9)
    return join(cut(lane(23.2, 8.8), stroke([(7, 8.8), (10, 11.7), (15, 20.3)], 7.2)),
                lane(8.8, 23.2), arrow(19.6, 8.8), arrow(19.6, 23.2))


def headphones():
    cups = (box(x, 17.2, x + 6.6, 27.6, 2.9) for x in (3.8, 21.6))
    return join(stroke([(5.4, 20), *bend(16, 15.4, 10.6, 180, 360, 16), (26.6, 20)], 2.9), *cups)


def chevron():
    return stroke([(10.6, 6.6), (18, 14), (10.6, 21.4)], 3.4)


def song_list():
    rows = ((8.6, 27.4), (16, 27.4), (23.4, 21.5))
    return join(*(join(circle(6, y, 2.1), line(12.2, y, end, y, 3.1)) for y, end in rows))


def checked():
    return cut(circle(16, 16, 12.6), stroke([(10.2, 16.4), (14.3, 20.4), (21.8, 12.2)], 3.1))


def info():
    return join(outline(circle(16, 16, 12.2), 2.7), circle(16, 10.6, 1.8),
                line(16, 15.4, 16, 21.4, 3))


def moon():
    return cut(circle(15.2, 16.8, 11.8), circle(21.2, 11, 10.2))


def note():
    """Two joined notes, about 84 wide and 87 high, around the middle of 100 x 100."""
    heads = ellipse(24.5, 81, 15.5, 12, 20), ellipse(77.5, 71, 15.5, 12, 20)
    beam = polygon([(32, 17.5), (92.5, 6), (92.5, 25.5), (32, 37)], 3.2)
    return join(*heads, box(32, 20, 40, 80), box(84.5, 10, 92.5, 70), beam)


def masks():
    """Size and shape of each mask, in the order of icons.rs."""
    return [
        (44, mirror(next_song(), 44)), (44, next_song()), (44, play(44)), (44, pause(44)),
        (28, play(28)), (28, pause(28)),
        (32, heart()), (32, outline(heart(), 2.7)),
        (32, in_order()), (32, loop()), (32, repeat_one()), (32, shuffle()),
        (32, headphones()), (28, mirror(chevron(), 28)), (28, chevron()), (32, song_list()),
        (32, checked()), (32, outline(circle(16, 16, 12.2), 2.6)), (32, info()), (32, moon()),
        (72, move(note(), 7, 7, 0.58)),
    ]


def packed(width, height, shape, left=0, top=0):
    """Two pixels a byte, 16 steps each."""
    steps = [round(cover(shape, left + x, top + y) * 15) for y in range(height) for x in range(width)]
    return bytes(a << 4 | b for a, b in zip(steps[::2], steps[1::2]))


# ---- the app's own icon: a band with sound in it, on amber ----

APP = 117
INK, TOP, BOTTOM = (28, 20, 5), (255, 200, 82), (255, 138, 30)


def app_sign():
    """The band is a capsule, and the sound in it three bars."""
    c = APP / 2
    bars = (box(c + x - 3.3, c - h / 2, c + x + 3.3, c + h / 2, 3.3)
            for x, h in ((-11, 20), (0, 42), (11, 28)))
    return cut(box(c - 24, c - 41, c + 24, c + 41, 24), *bars)


SIGN = (34, 16, 50, 86)  # left, top, width, height of the box around it


def plugin_sign():
    """The plugin sends songs to the band: an arrow into the same capsule."""
    c = APP / 2
    arrow = join(line(c, c - 19, c, c + 18, 6.6), stroke([(c - 12, c + 7), (c, c + 19), (c + 12, c + 7)], 6.6))
    return cut(box(c - 24, c - 41, c + 24, c + 41, 24), arrow)


def app_color(x, y, disc, sign):
    """Red, green, blue and opacity. The same sum is in icons.rs."""
    share = min(1, max(0, y / (APP - 1)))
    amber = [a + (b - a) * share for a, b in zip(TOP, BOTTOM)]
    return [*(round(a + (b - a) * sign) for a, b in zip(amber, INK)), round(disc * 255)]


# ---- pictures for a PC ----

def png(width, height, pixels):
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    rows = b''.join(b'\0' + pixels[y * width * 4:(y + 1) * width * 4] for y in range(height))
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>2I5B', width, height, 8, 6, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(rows, 9)) + chunk(b'IEND', b''))


def app_picture(size, sign):
    """The icon of the app or of the plugin in any size."""
    scale, out = size / APP, bytearray()
    disc = circle(size / 2, size / 2, 58 * scale)
    sign = move(sign, 0, 0, scale)
    for y in range(size):
        for x in range(size):
            out += bytes(app_color(x / scale, y / scale, cover(disc, x, y), cover(sign, x, y)))
    return png(size, size, bytes(out))


def sheet():
    """All masks in white on black, four times as large, and below them in their real size."""
    zoom, gap, columns, made = 4, 16, 7, masks()
    cell = 72 * zoom + gap
    rows = -(-len(made) // columns)
    width, height = columns * cell + gap, rows * cell + 2 * gap + 72
    out = bytearray(b'\0\0\0\xff' * (width * height))

    def put(x, y, value):
        out[(y * width + x) * 4:(y * width + x) * 4 + 3] = bytes([value] * 3)
    left = gap
    for at, (size, shape) in enumerate(made):
        x0, y0 = gap + at % columns * cell, gap + at // columns * cell
        for y in range(size):
            for x in range(size):
                value = round(cover(shape, x, y) * 15) * 17
                for i in range(zoom * zoom):
                    put(x0 + x * zoom + i % zoom, y0 + y * zoom + i // zoom, 24 + value * 231 // 255)
                put(left + x, height - gap - 72 + y, value)
        left += size + gap
    return png(width, height, bytes(out))


def main():
    if len(sys.argv) > 2:
        sys.exit(__doc__)
    if len(sys.argv) == 2:
        folder = Path(sys.argv[1])
        folder.mkdir(parents=True, exist_ok=True)
        (folder / 'icon.png').write_bytes(app_picture(480, app_sign()))
        (folder / 'icon-on-the-band.png').write_bytes(app_picture(APP, app_sign()))
        (folder / 'sheet.png').write_bytes(sheet())
        return
    ASSETS.mkdir(parents=True, exist_ok=True)
    (ASSETS / 'icons.bin').write_bytes(b''.join(packed(size, size, shape) for size, shape in masks()))
    left, top, width, height = SIGN
    (ASSETS / 'app.bin').write_bytes(bytes(SIGN) + packed(width, height, app_sign(), left, top))
    (ROOT / 'plugin' / 'astrobox' / 'icon.png').write_bytes(app_picture(192, plugin_sign()))
    for name in ('icons.bin', 'app.bin'):
        print(name, (ASSETS / name).stat().st_size, 'bytes')


if __name__ == '__main__':
    main()
