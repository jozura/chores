#!/usr/bin/env python3
"""Chart of a week's nutrients against the Finnish nutrition recommendations 2024 (NNR 2023).

Reads the JSON of `chores nutrients --json` and draws:
  * vitamins and minerals as % of the recommended (RI) or adequate (AI) intake,
  * the energy distribution (% of energy) against the recommended ranges,
  * energy, fibre and salt as a summary line.

Installed with nix, this is the `chores-nutrients` command (same arguments).

Usage (in the nix dev shell, which provides matplotlib):
  python scripts/nutrients_chart.py              # this week; runs `chores nutrients --json`
  python scripts/nutrients_chart.py -1 --open    # last week, then open the image
  chores nutrients +1 --json | python scripts/nutrients_chart.py -i - -o next-week.png
Extra arguments before the options (a week, --db PATH, --profile P) are passed to `chores`.
"""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402
from matplotlib.patches import FancyBboxPatch, Rectangle  # noqa: E402

# Light-mode chart tokens (dataviz reference palette): one data color; everything else is ink/chrome.
SURFACE = "#fcfcfb"
INK = "#0b0b0b"
INK_2 = "#52514e"
MUTED = "#898781"
GRID = "#e1e0d9"
BASELINE = "#c3c2b7"
SERIES = "#2a78d6"

BAR_PX = 16  # bar thickness (<= 24 px)
ROW_PX = 30  # row pitch
DPI = 100
CAP = 250  # % beyond which bars are cut (the label still shows the real value)


def load(args_for_chores: list[str], input_file: str | None) -> dict:
    if input_file == "-":
        return json.load(sys.stdin)
    if input_file:
        return json.loads(Path(input_file).read_text())
    repo = Path(__file__).resolve().parent.parent
    exe = shutil.which("chores") or str(repo / "target" / "release" / "chores")
    cmd = [exe] if Path(exe).exists() else ["cargo", "run", "-q", "--release", "--"]
    out = subprocess.run(cmd + ["nutrients", *args_for_chores, "--json"], check=True, capture_output=True, text=True, cwd=repo)
    return json.loads(out.stdout)


def fmt(x: float) -> str:
    return f"{x:.0f}" if abs(x) >= 100 else f"{x:.1f}".rstrip("0").rstrip(".")


def rounded_bar(ax, y: float, width: float, px_per_x: float, px_per_y: float):
    """A horizontal bar from 0 to `width`, square at the baseline, 4 px rounded at the data end."""
    h = BAR_PX / px_per_y
    r = min(4 / px_per_x, width / 2)
    if width <= 0:
        return
    # Rounded box over the whole bar, then a square box hiding the rounding at the baseline.
    ax.add_patch(
        FancyBboxPatch(
            (0, y - h / 2), width, h,
            boxstyle=f"round,pad=0,rounding_size={r}",
            mutation_aspect=px_per_x / px_per_y,
            linewidth=0, facecolor=SERIES,
        )
    )
    ax.add_patch(Rectangle((0, y - h / 2), max(width - r, 0), h, linewidth=0, facecolor=SERIES))


def style_axis(ax, title: str):
    ax.set_facecolor(SURFACE)
    for side in ("top", "right", "left"):
        ax.spines[side].set_visible(False)
    ax.spines["bottom"].set_color(BASELINE)
    ax.tick_params(axis="x", colors=MUTED, labelsize=8, length=0)
    ax.tick_params(axis="y", colors=INK, labelsize=9, length=0)
    ax.grid(axis="x", color=GRID, linewidth=0.8)
    ax.set_axisbelow(True)
    ax.set_title(title, loc="left", fontsize=11, color=INK, fontweight="bold", pad=10)


def percent_panel(fig, ax, rows: list[dict], title: str, xmax: float):
    style_axis(ax, title)
    n = len(rows)
    ax.set_ylim(n - 0.5, -0.5)
    ax.set_xlim(0, xmax)
    fig.canvas.draw()
    bbox = ax.get_window_extent()
    px_per_x = bbox.width / xmax
    px_per_y = bbox.height / n

    labels = []
    for i, r in enumerate(rows):
        pct = r["percent"]
        rounded_bar(ax, i, min(pct, CAP), px_per_x, px_per_y)
        value = f"{pct:.0f} %  ·  {fmt(r['per_day'])} of {fmt(r['target'])} {r['unit']}"
        if pct > CAP:
            value += "  (bar cut)"
        if r["over_upper"]:
            value += f"  · over the upper limit {fmt(r['upper'])}"
        # A surface-colored backing keeps the 100 % line from running through the label.
        ax.text(min(pct, CAP) + 8 / px_per_x, i, value, va="center", ha="left", fontsize=8, color=INK_2, zorder=3,
                bbox={"boxstyle": "square,pad=0.15", "facecolor": SURFACE, "edgecolor": "none"})
        labels.append(f"{r['name']} (AI)" if r["kind"] == "ai" else r["name"])
    ax.set_yticks(range(n), labels)
    ax.axvline(100, color=INK_2, linewidth=1, linestyle=(0, (3, 2)), zorder=2)
    ax.set_xticks([0, 50, 100, 150, 200, 250][: int(xmax // 50) + 1])
    ax.set_xticklabels([f"{t} %" for t in ax.get_xticks()])


def energy_panel(ax, rows: list[dict]):
    style_axis(ax, "Energy distribution (% of energy)")
    n = len(rows)
    ax.set_ylim(n - 0.5, -0.5)
    xmax = max(70, max(r["e_percent"] for r in rows) + 10)
    ax.set_xlim(0, xmax)
    for i, r in enumerate(rows):
        lo = r["min"] if r["min"] is not None else 0
        hi = r["max"] if r["max"] is not None else xmax
        # Recommended range: a neutral band (chrome, not data).
        ax.add_patch(Rectangle((lo, i - 0.22), hi - lo, 0.44, facecolor=GRID, linewidth=0))
        ax.plot(r["e_percent"], i, marker="o", markersize=8, color=SERIES, markeredgecolor=SURFACE, markeredgewidth=2)
        verdict = "in range" if r["in_range"] else ("below range" if r["min"] is not None and r["e_percent"] < r["min"] else "above range")
        rng = f"{lo:g}–{hi:g}" if r["min"] is not None and r["max"] is not None else (f"under {hi:g}" if r["min"] is None else f"at least {lo:g}")
        # Labels in their own column right of the plot, so they never cover a marker.
        ax.text(1.02, i, f"{r['e_percent']:.0f} E%  ·  {verdict} ({rng})", va="center", ha="left", fontsize=8,
                color=INK_2, transform=ax.get_yaxis_transform())
    ax.set_yticks(range(n), [r["name"] for r in rows])
    ax.set_xticks(range(0, int(xmax) + 1, 10))
    ax.set_xticklabels([f"{t}" for t in range(0, int(xmax) + 1, 10)])


def parse_args(argv: list[str]) -> tuple[dict, list[str]]:
    """The script's own options (-i, -o, --open); everything else goes to `chores nutrients`, in order."""
    opts = {"input": None, "output": None, "open": False}
    passthrough = []
    it = iter(argv)
    for a in it:
        if a in ("-h", "--help"):
            print(__doc__)
            sys.exit(0)
        elif a in ("-i", "--input"):
            opts["input"] = next(it, None)
        elif a in ("-o", "--output"):
            opts["output"] = next(it, None)
        elif a == "--open":
            opts["open"] = True
        else:
            passthrough.append(a)
    return opts, passthrough


def main():
    opts, passthrough = parse_args(sys.argv[1:])
    data = load(passthrough, opts["input"])
    r = data["report"]

    vitamins = [n for n in r["nutrients"] if n["group"] == "vitamin"]
    minerals = [n for n in r["nutrients"] if n["group"] == "mineral"]
    energy = r["energy_distribution"]
    xmax = min(CAP, max(150, max(n["percent"] for n in r["nutrients"]) * 1.05)) + 120  # room for labels

    rows = len(vitamins) + len(minerals) + len(energy)
    height_px = rows * ROW_PX + 3 * 70 + 150
    fig = plt.figure(figsize=(11, height_px / DPI), dpi=DPI, facecolor=SURFACE)
    gs = fig.add_gridspec(3, 1, height_ratios=[len(vitamins), len(minerals), len(energy)], hspace=0.55,
                          left=0.2, right=0.97, top=1 - 150 / height_px, bottom=40 / height_px)

    fig.text(0.02, 1 - 30 / height_px, f"Nutrients · {data['week']}", fontsize=15, fontweight="bold", color=INK)
    fig.text(0.02, 1 - 55 / height_px,
             f"{r['profile_title']} · daily average over {r['days']} day(s) with diary entries · {data['source']}",
             fontsize=9, color=INK_2)
    salt_note = "over the limit" if r["salt_g_per_day"] > r["salt_max_g"] else "within the limit"
    summary = (f"Energy {r['energy_kcal_per_day']:.0f} kcal (reference {r['reference_energy_kcal']:.0f} at moderate activity)   ·   "
               f"Fibre {r['fibre_g_per_day']:.1f} g (at least {r['fibre_target_g']:.0f} g)   ·   "
               f"Salt {r['salt_g_per_day']:.1f} g (under {r['salt_max_g']:.0f} g: {salt_note})")
    fig.text(0.02, 1 - 85 / height_px, summary, fontsize=10, color=INK)
    if r["warnings"]:
        fig.text(0.02, 1 - 105 / height_px, "Note: " + "; ".join(r["warnings"]), fontsize=8, color=INK_2)

    percent_panel(fig, fig.add_subplot(gs[0]), vitamins, "Vitamins (% of recommended intake)", xmax)
    percent_panel(fig, fig.add_subplot(gs[1]), minerals, "Minerals (% of recommended intake)", xmax)
    energy_ax = fig.add_subplot(gs[2])
    pos = energy_ax.get_position()
    energy_ax.set_position([pos.x0, pos.y0, pos.width * 0.68, pos.height])  # room for the label column
    energy_panel(energy_ax, energy)
    fig.text(0.02, 12 / height_px,
             "Dashed line = 100 % of the recommendation. AI = adequate intake (less certain than a recommended intake). "
             "Bars over 250 % are cut; labels show the real value.  "
             f"Food data: {data.get('food_data', 'Finnish Institute for Health and Welfare, Fineli (CC BY 4.0)')}.",
             fontsize=8, color=MUTED)

    out = opts["output"] or f"nutrients-{data['from']}.png"
    fig.savefig(out, facecolor=SURFACE)
    print(out)
    if opts["open"]:
        opener = "open" if sys.platform == "darwin" else "xdg-open"
        subprocess.Popen([opener, out], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=os.environ)


if __name__ == "__main__":
    main()
