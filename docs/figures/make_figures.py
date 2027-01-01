"""Rebuild every README figure from the crate's own output.

    python3 docs/figures/make_figures.py

Runs `cargo run --release --example proving_ground -- json` (the anchoring traces) and
`cargo run --release --example estimates` (the table the README prints, parsed back from
its markdown), about two seconds after the build, and draws the SVGs next to this file.
Standard library only; svgkit.py is the drawing helper.
"""

import json
import math
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from svgkit import AXIS, GRID, INK, INK2, SERIES, Svg  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(HERE))


def cargo(*args):
    return subprocess.run(["cargo", "run", "--quiet", "--release", "--example", *args],
                          cwd=ROOT, check=True, capture_output=True, text=True).stdout


A = json.loads(cargo("proving_ground", "--", "json"))
EST = cargo("estimates")


def save(svg, name):
    svg.save(os.path.join(HERE, name))
    print("wrote", name)


def num(s):
    return float(s.replace(",", ""))


# ------------------------------------------- parse the main estimates table
rows = []
lines = EST.splitlines()
start = next(i for i, ln in enumerate(lines) if ln.startswith("| estimate | δ |"))
for ln in lines[start + 2:]:
    if not ln.startswith("|"):
        break
    c = [x.strip() for x in ln.strip("|").split("|")]
    p95, mx = (num(x) for x in c[5].split("/"))
    rows.append(dict(est=c[0], delta=None if c[1] == "-" else num(c[1]), syncs=num(c[2]),
                     bytes=num(c[3]), p95=p95, max=mx, stale=num(c[6].rstrip("%")), never=int(c[7])))
base = next(r for r in rows if r["est"] == "always sync")["bytes"]
COL = {"always sync": INK, "versions behind": SERIES[0], "local drift, sum": SERIES[1],
       "local drift, max key": SERIES[2]}

# ----------------------------------------------------- 1. anchoring trace
d = A["delta"]
obs, dist, cons = A["ObserveSteps"], A["DistanceFromSynced"], A["ConsecutiveSamples"]
n = len(obs)
s = Svg(760, 400, "An anchored deadband against a consecutive one under slow drift",
        f"A value drifting {A['drift']} per sample. The planner fed the sum of changes since the last sync "
        f"(anchored) syncs every few samples and the held value stays within delta = {d:g}. The planner fed "
        "the change since the previous sample (consecutive) is never due, so the held value stays at 0.")
s.text(24, 28, "Anchor the deadband to the last sync, or slow drift is never seen (Proposition 4)", size=14,
       weight=600)
s.text(24, 48, f"SyncPlanner::new({d:g}, 32), a value drifting {A['drift']} per sample; first {n} of 1,000 samples",
       size=12, fill=INK2)
ymax = math.ceil(obs[-1][0] + 1)
m = s.frame(72, 70, 600, 340, (0, n), (0, ymax), list(range(0, n + 1, 5)), list(range(0, ymax + 1, 2)),
            xlabel="sample", ylabel="value")
# band: held ± delta for the anchored planner
band_top = [m(t + 1, min(ymax, h + d)) for t, (x, h) in enumerate(obs)]
band_bot = [m(t + 1, max(0, h - d)) for t, (x, h) in enumerate(obs)]
s.poly(band_top + band_bot[::-1], stroke="none", fill="#fde3d6", closed=True)


def steps(pts):
    out = []
    for t, (x, h) in enumerate(pts):
        out += [m(t, h if t == 0 else pts[t - 1][1]), m(t + 1, h if t == 0 else pts[t - 1][1]), m(t + 1, h)]
    return out


s.poly([m(0, 0)] + [m(t + 1, x) for t, (x, h) in enumerate(obs)], stroke=INK, sw=2)
s.poly([m(0, 0)] + [m(t + 1, h) for t, (x, h) in enumerate(obs)][:1] + steps(obs), stroke=SERIES[1], sw=2)
s.poly([m(0, 0), m(n, cons[-1][1])], stroke=SERIES[2], sw=3)
for t, (x, h) in enumerate(obs):
    if t > 0 and h != obs[t - 1][1] or (t == 0 and h != 0):
        s.circle(*m(t + 1, h), r=4, fill=SERIES[1])
# direct labels
xe, he = obs[-1]
s.text(m(n, xe)[0] + 8, m(n, xe)[1] + 4, "true value", size=12, fill=INK)
s.text(m(n, he)[0] + 8, m(n, he)[1] + 22, "held, anchored", size=12, fill=INK)
s.text(m(n, he)[0] + 8, m(n, he)[1] + 37, "(dots: syncs)", size=11, fill=INK2)
s.text(m(n, 0)[0] + 8, m(n, 0)[1] - 6, "held, consecutive", size=12, fill=INK)
s.text(m(n, 0)[0] + 8, m(n, 0)[1] + 9, "(never due)", size=11, fill=INK2)
s.text(m(1, 11.6)[0], m(1, 11.6)[1], "shaded: held ± δ around the anchored held value;", size=11, fill=INK2)
s.text(m(1, 11.6)[0], m(1, 11.6)[1] + 15, "the true value never leaves it", size=11, fill=INK2)
s.text(24, 388, "Over all 1,000 samples: anchored error at most 0.90, consecutive error 300 at the end "
       "(the README's anchoring table).", size=11, fill=INK2)
save(s, "anchoring.svg")

# ----------------------------------- 2. what each estimate bounds, two panels
s = Svg(980, 420, "What each divergence estimate buys and what it bounds",
        "Left: stale reads against bytes for every row of the README's estimate table (512 replicas, 256 keys, "
        "2,000 rounds). Right: the largest number of versions any replica fell behind, against the deadband, "
        "on log scales; the versions-behind estimate sits on the line delta minus 1, the local-drift "
        "estimates thousands of versions above it.")
s.text(24, 28, "A deadband bounds what its estimate bounds (Proposition 5)", size=14, weight=600)
s.text(24, 48, "every point is a row of the table printed by cargo run --release --example estimates "
       "(512 replicas, 256 keys, 2,000 rounds, digest every 32)", size=12, fill=INK2)
# left panel: x = log10(bytes / always), y = stale %
L0, L1, T0, T1 = 80, 450, 80, 350
lx = lambda b: math.log10(b / base)  # noqa: E731
xs = [lx(r["bytes"]) for r in rows]
xa, xb = -4, 0.2
m = s.frame(L0, T0, L1, T1, (xa, xb), (0, 100), [-4, -3, -2, -1, 0], [0, 25, 50, 75, 100],
            xlabel="bytes, relative to always syncing (log scale)", ylabel="stale reads (%)",
            xfmt=lambda v: {0: "1", -1: "1/10", -2: "1/100", -3: "1/1,000", -4: "1/10,000"}[int(v)],
            yfmt=lambda v: f"{v:g}")
s.text(L0, T0 - 10, "Cheaper syncing, staler reads", size=13, weight=600)
# orange (sum) under green (max key), larger, so coinciding points both show
big = ("local drift, sum", "always sync")
for r in sorted(rows, key=lambda r: r["est"] not in big):
    x, y = m(lx(r["bytes"]), r["stale"])
    s.circle(x, y, r=7 if r["est"] in big else 5, fill=COL[r["est"]])
# labels: position per point, chosen so none collide (each names its δ)
place = {
    ("always sync", None): None,
    ("versions behind", 8): (8, -6, "start", "δ 8 and always"),
    ("local drift, sum", 2): None,
    ("local drift, max key", 1): (8, 16, "start", "δ 1 (max key), δ 2 (sum)"),
    ("local drift, sum", 8): (8, -8, "start", "δ 8"),
    ("local drift, max key", 2): (-8, 4, "end", "δ 2"),
    ("local drift, max key", 4): (8, 16, "start", "δ 4"),
}
for r in rows:
    x, y = m(lx(r["bytes"]), r["stale"])
    key = (r["est"], None if r["delta"] is None else int(r["delta"]))
    default = (8, -6, "start", f"δ {r['delta']:g}") if r["delta"] is not None else None
    dx, dy, anc, t = place.get(key, default) or (0, 0, "start", "")
    if t:
        s.text(x + dx, y + dy, t, size=11, fill=INK2, anchor=anc)
# legend under the left panel title
lg = [("versions behind", SERIES[0]), ("local drift, sum", SERIES[1]), ("local drift, max key", SERIES[2]),
      ("always sync", INK)]
# right panel: log-log, x = delta, y = max versions behind
R0, R1 = 600, 940
xa2, xb2 = 0, math.log10(1000)
ya2, yb2 = 0, math.log10(30000)
m2 = s.frame(R0, T0, R1, T1, (xa2, xb2), (ya2, yb2), [0, 1, 2, 3], [0, 1, 2, 3, 4],
             xlabel="deadband δ (log scale)", ylabel="max versions behind (log)",
             xfmt=lambda v: f"{10 ** v:,.0f}", yfmt=lambda v: f"{10 ** v:,.0f}")
s.text(R0, T0 - 10, "Versions behind never reaches δ; local drift has no bound", size=13, weight=600)
# reference line y = delta - 1 for delta in [2, 1000]
ref = [m2(math.log10(dd), math.log10(dd - 1)) for dd in [2, 3, 5, 10, 30, 100, 300, 1000]]
s.poly(ref, stroke=INK2, sw=1.5, extra='stroke-dasharray="4 4"')
s.text(m2(math.log10(300), math.log10(299))[0] + 6, m2(math.log10(300), math.log10(299))[1] + 22,
       "line: δ − 1", size=11, fill=INK2)
s.text(m2(0.05, 4.32)[0], m2(0.05, 4.32)[1], "local drift: thousands of versions behind at δ 1 to 8", size=11,
       fill=INK2)
for r in rows:
    if r["delta"] is None or r["max"] <= 0:
        continue
    x, y = m2(math.log10(r["delta"]), math.log10(r["max"]))
    s.circle(x, y, r=5, fill=COL[r["est"]])
    if r["est"] == "versions behind":
        s.text(x - 8, y - 8, f"{r['max']:,.0f}", size=11, fill=INK2, anchor="end")
# legend across the bottom
lx0 = 80
for name, col in lg:
    s.circle(lx0, 402, r=5, fill=col)
    s.text(lx0 + 10, 406, name, size=12, fill=INK)
    lx0 += 26 + 7.2 * len(name) + 20
save(s, "estimates.svg")
