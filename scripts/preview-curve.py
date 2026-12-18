#!/usr/bin/env python3
"""Compare three terminal renderings of the dashboard's exponential curve."""

import argparse
import math
import shutil

BG = (15, 21, 30)
TEXT = (227, 237, 245)
MINT = (88, 230, 176)
MUTED = (155, 173, 194)
RULE = (52, 67, 85)
GOLD = (255, 203, 115)
STYLES = ("rounded", "braille", "blended")
HEIGHT = 7
RESET = "\033[0m"


def paint(char, fg, bg=BG):
    return f"\033[38;2;{fg[0]};{fg[1]};{fg[2]};48;2;{bg[0]};{bg[1]};{bg[2]}m{char}"


def cell(style, x, row, scale, color):
    # Sample at the same column centers as the dashboard, in rows above the axis.
    def height(offset):
        return HEIGHT * math.exp(-(x + offset) / scale) - row

    if style == "rounded":
        level = max(0, min(8, round(height(0) * 8)))
        return paint(" ▁▂▃▄▅▆▇█"[level], color)

    if style == "braille":
        bits = 0
        for offset, dots in [(-0.25, (7, 3, 2, 1)), (0.25, (8, 6, 5, 4))]:
            count = max(0, min(4, round(height(offset) * 4)))
            for dot in dots[:count]:
                bits |= 1 << (dot - 1)
        return paint(chr(0x2800 + bits) if bits else " ", color)

    # A lower half block lets the terminal color each half independently.
    def blend(half):
        samples = (height((i + 0.5) / 32 - 0.5) for i in range(32))
        coverage = sum(max(0, min(1, 2 * h - half)) for h in samples) / 32
        return tuple(round(b + coverage * (c - b)) for b, c in zip(BG, color))

    return paint("▄", blend(0), blend(1))


def render(style, width, work):
    scale = (width - 1) / 5
    marker = int(min(work, 5) * scale + 0.5)
    title = f"{style.capitalize()}   {work:.2f}× mean   {-math.expm1(-work):.2%} reached"
    print(paint(title.ljust(width), TEXT) + RESET)
    for row in reversed(range(HEIGHT)):
        print("".join(
            cell(style, x, row, scale, MINT if x < marker else MUTED)
            for x in range(width)
        ) + RESET)

    axis = [paint("─", RULE)] * width
    labels = [" "] * width
    for t, label in [(1, "mean"), (math.log(10), "90%"), (math.log(100), "99%")]:
        x = int(t * scale + 0.5)
        axis[x] = paint("┬", GOLD)
        labels[x - 1:x - 1 + len(label)] = label
    axis[marker] = paint("▶" if work > 5 else "▲", TEXT)
    print("".join(axis) + RESET)
    print(paint("".join(labels), GOLD) + RESET)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--style", choices=STYLES, help="show only one rendering")
    parser.add_argument("--work", type=float, default=0.39, help="elapsed multiples of mean work")
    parser.add_argument("--width", type=int, help="columns (default 84 or smaller to fit)")
    args = parser.parse_args()
    width = args.width if args.width is not None else min(84, shutil.get_terminal_size().columns - 1)
    if not 42 <= width <= 160:
        parser.error("use a graph width of 42 to 160 columns")
    if not math.isfinite(args.work) or args.work < 0:
        parser.error("work must be finite and nonnegative")
    for style in ([args.style] if args.style else STYLES):
        render(style, width, args.work)


if __name__ == "__main__":
    main()
