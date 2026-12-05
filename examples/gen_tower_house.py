#!/usr/bin/env python3
"""Generate tower_house.atello — storybook medieval half-timbered tower house.

Atello v1 has no loops / booleans, so layouts are computed here and emitted
as explicit statements. Openings are handled by OMISSION (no boolean cut).
Three passes (Senior 3D Artist skill): --pass 1 = primary forms (blockout),
--pass 2 = secondary (timber, windows, shingles, trims), --pass 3 = micro
detail (wear, variation, story props). Passes are cumulative.

Layout (locked, see BREAKDOWN.md): front faces -Y. House X -3.5..+3.5,
Y -2.5..+2.5. Ground floor z 0-3.0 (red plaster), upper floor z 3.0-6.0
(half-timbered), gable roof ridge along X, z 6.0-8.6. Tower centre (-4.7, 0),
octagonal shaft r=1.55, z 0-9.6; gallery z 9.6-11.4 (r=1.85); cone z 11.4-15.4
(base r=2.05); spire to z 16.3. Total height ~16.3 m, house ~8.6 m.
"""
import argparse
import math
import os

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "tower_house.atello")

# ---------------------------------------------------------------- helpers
def f(v):
    s = f"{v:.3f}".rstrip("0").rstrip(".")
    return "0" if s in ("", "-0") else s

def tup(p):
    return f"({f(p[0])}, {f(p[1])}, {f(p[2])})"

def mat(name, color, metallic=0.0, roughness=0.85):
    return (f'mat("{name}", color=({f(color[0])}, {f(color[1])}, {f(color[2])}), '
            f"metallic={f(metallic)}, roughness={f(roughness)})")

# ---------------------------------------------------------------- palette (sRGB 0..1; exporter converts to linear)
STONE      = (0.40, 0.37, 0.32)
STONE_DARK = (0.32, 0.30, 0.26)
STONE_LT   = (0.50, 0.46, 0.40)
PLASTER_RED   = (0.62, 0.38, 0.34)
PLASTER_CREAM = (0.88, 0.84, 0.76)
TIMBER_DARK = (0.25, 0.18, 0.12)
WOOD_MID    = (0.45, 0.32, 0.20)
WOOD_LIGHT  = (0.60, 0.45, 0.28)
SHINGLE_A = (0.26, 0.24, 0.22)
SHINGLE_B = (0.20, 0.19, 0.17)
SHINGLE_C = (0.32, 0.26, 0.22)
TERRA     = (0.55, 0.30, 0.22)
GLASS_DARK = (0.20, 0.18, 0.16)
FLAG_RED  = (0.65, 0.15, 0.12)
METAL_DARK = (0.12, 0.12, 0.14)
GROUND    = (0.55, 0.50, 0.42)
CLOTH     = (0.82, 0.78, 0.68)
MOSS      = (0.25, 0.28, 0.18)
FLOWER_RED = (0.70, 0.20, 0.18)
FLOWER_YEL = (0.85, 0.65, 0.25)

# ---------------------------------------------------------------- geometry constants
TOWER_X, TOWER_Y = -4.7, 0.0
TOWER_R = 1.55          # shaft circumradius (octagon)
TOWER_H = 9.6           # shaft height
GALLERY_R = 1.85
GALLERY_Z0, GALLERY_Z1 = 9.6, 11.4
CONE_R0, CONE_Z0, CONE_H = 2.05, 11.4, 4.0
HOUSE_X0, HOUSE_X1 = -3.5, 3.5
HOUSE_Y0, HOUSE_Y1 = -2.5, 2.5
GF_Z1 = 3.0             # ground floor top
UF_Z1 = 6.0             # upper floor top
ROOF_Z1 = 8.6           # ridge height
ROOF_HALF = 3.0         # roof half-span in Y (with 0.5 overhang)

# ================================================================= PASS 1 — primary forms
def pass1(lines):
    lines.append("# ===== PASS 1 — PRIMARY FORMS (blockout: silhouette + proportions) =====")
    lines.append("")
    lines.append("# --- Ground base: thin earth/stone disc ---")
    lines.append(f'ground_base = cyl(6.5, 0.15, segs=48) | move(0, 0, 0.075) | {mat("ground", GROUND, 0.0, 0.95)}')
    lines.append("")
    lines.append("# --- Tower shaft: octagonal stone prism + plinth ---")
    lines.append("# (rot 22.5 deg about Z so a flat octagon face fronts -Y, not a vertex)")
    lines.append(f'tower_plinth = cyl(1.75, 0.6, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, {f(TOWER_Y)}, 0.3) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    lines.append(f'tower_shaft = cyl({f(TOWER_R)}, {f(TOWER_H)}, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, {f(TOWER_Y)}, {f(TOWER_H / 2)}) | {mat("stone", STONE, 0.0, 0.95)}')
    lines.append("")
    lines.append("# --- Tower gallery: slab + core (timber frame added in Pass 2) ---")
    lines.append(f'gallery_slab = cyl({f(GALLERY_R)}, 0.25, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, {f(TOWER_Y)}, {f(GALLERY_Z0 + 0.125)}) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    lines.append(f'gallery_core = cyl(1.7, {f(GALLERY_Z1 - GALLERY_Z0 - 0.25)}, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, {f(TOWER_Y)}, {f(GALLERY_Z0 + 0.25 + (GALLERY_Z1 - GALLERY_Z0 - 0.25) / 2)}) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    lines.append("")
    lines.append("# --- Tower cone (under-roof; Pass 2 adds shingle rings proud of it) + spire ---")
    lines.append(f'tower_cone = cone(1.95, 0.05, {f(CONE_H)}, segs=16) | move({f(TOWER_X)}, {f(TOWER_Y)}, {f(CONE_Z0 + CONE_H / 2)}) | {mat("shingle_a", SHINGLE_A, 0.0, 0.8)}')
    lines.append(f'spire = cyl(0.04, 0.9, segs=8) | move({f(TOWER_X)}, {f(TOWER_Y)}, {f(CONE_Z0 + CONE_H + 0.45)}) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    lines.append(f'finial = sphere(0.09, segs=32) | move({f(TOWER_X)}, {f(TOWER_Y)}, {f(CONE_Z0 + CONE_H + 0.95)}) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    lines.append("")
    lines.append("# --- House: plinth + ground floor (red plaster) + upper floor (cream) ---")
    lines.append(f'house_plinth = box(7.2, 5.2, 0.4) | move(0, 0, 0.2) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    lines.append(f'house_ground = box(7.0, 5.0, {f(GF_Z1)}) | move(0, 0, {f(GF_Z1 / 2)}) | {mat("plaster_red", PLASTER_RED, 0.0, 0.9)}')
    lines.append(f'house_upper = box(7.0, 5.0, {f(UF_Z1 - GF_Z1)}) | move(0, 0, {f((GF_Z1 + UF_Z1) / 2)}) | {mat("plaster_cream", PLASTER_CREAM, 0.0, 0.9)}')
    lines.append("")
    lines.append("# --- House gable roof: triangular prism, ridge along X ---")
    lines.append(f'house_roof = extrude2d([(0, {f(-ROOF_HALF)}), ({f(ROOF_Z1 - UF_Z1)}, 0), (0, {f(ROOF_HALF)})], 0, 7.6) | rot(0, -90, 0) | move(3.8, 0, {f(UF_Z1)}) | {mat("shingle_a", SHINGLE_A, 0.0, 0.8)}')
    lines.append("")

# ================================================================= PASS 2 — secondary
def _multi(name, prim, positions, material=None):
    """One part: first copy via move, the rest via add(). positions = [(x,y,z)].
    material=None leaves the part unmaterialed (for locals merged later)."""
    assert positions, f"{name}: no positions"
    first, rest = positions[0], positions[1:]
    line = f"{name} = {prim} | move{tup(first)}"
    if rest:
        line += f" | add({prim}, at=[{', '.join(tup(p) for p in rest)}])"
    if material:
        line += f" | {material}"
    return line

def pass2(lines):
    L = lines.append
    L("# ===== PASS 2 — SECONDARY (timber, windows, shingles, trims) =====")
    L("")
    # --- A. Tower stone course bands (proud octagonal rings) ---
    L("# --- A. Tower stone course bands (proud octagonal rings) ---")
    for z in (3.0, 6.0, 9.0):
        L(f'tower_band_{int(z)} = cyl(1.60, 0.18, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, 0, {f(z)}) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L("")
    # --- B. Tower slit windows (dark glass + stone sill, 4 cardinal faces) ---
    # Shaft apothem (face distance) = 1.55*cos(22.5deg) = 1.432; glass sits proud at 1.44.
    L("# --- B. Tower slit windows (dark glass + stone sill) ---")
    AP = 1.432
    slit_glass, slit_sill = [], []
    # front (-Y): z 2.0, 4.5, 7.0, 8.5 ; back (+Y): z 2.0, 5.0, 8.0
    for z in (2.0, 4.5, 7.0, 8.5):
        slit_glass.append((TOWER_X, -1.44, z))
        slit_sill.append((TOWER_X, -1.44, z - 0.39))
    for z in (2.0, 5.0, 8.0):
        slit_glass.append((TOWER_X, 1.44, z))
        slit_sill.append((TOWER_X, 1.44, z - 0.39))
    L(_multi("tower_win_glass_fb", "box(0.28, 0.06, 0.7)",
             slit_glass, mat("glass_dark", GLASS_DARK, 0.1, 0.15)))
    L(_multi("tower_win_sill_fb", "box(0.36, 0.1, 0.08)",
             slit_sill, mat("stone_dark", STONE_DARK, 0.0, 0.95)))
    slit_glass_ew, slit_sill_ew = [], []
    for z in (3.0, 6.5):
        slit_glass_ew.append((TOWER_X + 1.44, 0, z))
        slit_glass_ew.append((TOWER_X - 1.44, 0, z))
        slit_sill_ew.append((TOWER_X + 1.44, 0, z - 0.39))
        slit_sill_ew.append((TOWER_X - 1.44, 0, z - 0.39))
    L(_multi("tower_win_glass_ew", "box(0.06, 0.28, 0.7)",
             slit_glass_ew, mat("glass_dark", GLASS_DARK, 0.1, 0.15)))
    L(_multi("tower_win_sill_ew", "box(0.1, 0.36, 0.08)",
             slit_sill_ew, mat("stone_dark", STONE_DARK, 0.0, 0.95)))
    L("")
    # --- C. Tower gallery timber frame: 8 posts, rails, X-braces, small windows ---
    L("# --- C. Tower gallery timber frame ---")
    # posts at the octagon vertices (after the 22.5 deg rotation)
    post_pos = []
    for k in range(8):
        a = math.radians(22.5 + 45 * k)
        post_pos.append((TOWER_X + 1.72 * math.cos(a), 1.72 * math.sin(a), 10.625))
    L(_multi("gallery_posts", "box(0.12, 0.12, 1.55)", post_pos,
             mat("timber_dark", TIMBER_DARK, 0.0, 0.85)))
    L(f'gallery_rail_bot = cyl(1.78, 0.12, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, 0, 9.95) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'gallery_rail_top = cyl(1.78, 0.12, segs=8) | rot(0, 0, 22.5) | move({f(TOWER_X)}, 0, 11.3) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    # X-braces on the 4 cardinal faces (face apothem of r=1.7 core = 1.571)
    GAP = 1.571
    L(f'_gdiag = box(0.1, 0.08, 1.8) | rot(0, 46.1, 0)')
    L(f'_gdiag_m = box(0.1, 0.08, 1.8) | rot(0, -46.1, 0)')
    # front + back X: two diagonals each (one part per face)
    L(f'gallery_x_front = _gdiag | move({f(TOWER_X)}, {f(-GAP - 0.03)}, 10.625) | add(_gdiag_m, at=[({f(TOWER_X)}, {f(-GAP - 0.03)}, 10.625)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'gallery_x_back = _gdiag | move({f(TOWER_X)}, {f(GAP + 0.03)}, 10.625) | add(_gdiag_m, at=[({f(TOWER_X)}, {f(GAP + 0.03)}, 10.625)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'_gdiag_e = box(0.08, 0.1, 1.8) | rot(46.1, 0, 0)')
    L(f'_gdiag_e_m = box(0.08, 0.1, 1.8) | rot(-46.1, 0, 0)')
    L(f'gallery_x_east = _gdiag_e | move({f(TOWER_X + GAP + 0.03)}, 0, 10.625) | add(_gdiag_e_m, at=[({f(TOWER_X + GAP + 0.03)}, 0, 10.625)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'gallery_x_west = _gdiag_e | move({f(TOWER_X - GAP - 0.03)}, 0, 10.625) | add(_gdiag_e_m, at=[({f(TOWER_X - GAP - 0.03)}, 0, 10.625)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    # small gallery windows (upper part of the 4 cardinal faces, above the X crossing)
    L(_multi("gallery_win_fb", "box(0.4, 0.06, 0.5)",
             [(TOWER_X, -GAP - 0.03, 10.95), (TOWER_X, GAP + 0.03, 10.95)],
             mat("glass_dark", GLASS_DARK, 0.1, 0.15)))
    L(_multi("gallery_win_ew", "box(0.06, 0.4, 0.5)",
             [(TOWER_X + GAP + 0.03, 0, 10.95), (TOWER_X - GAP - 0.03, 0, 10.95)],
             mat("glass_dark", GLASS_DARK, 0.1, 0.15)))
    L("")
    # --- D. Tower cone shingle rings (10 stacked frustums, alternating shades) ---
    L("# --- D. Tower cone shingle rings (10 frustum courses, alternating shades) ---")
    all_rings = []
    for i in range(10):
        z0 = CONE_Z0 + i * 0.4
        z1 = z0 + 0.4
        rb = CONE_R0 * (1 - (z0 - CONE_Z0) / CONE_H)
        rt = CONE_R0 * (1 - (z1 - CONE_Z0) / CONE_H)
        shade = "a" if i % 2 == 0 else "b"
        L(f'_ring_{i} = cone({f(rb)}, {f(rt)}, 0.4, segs=16) | move({f(TOWER_X)}, 0, {f(z0 + 0.2)})')
        all_rings.append((i, shade))
    ev = [i for i, s in all_rings if s == "a"]
    od = [i for i, s in all_rings if s == "b"]
    L(f'cone_rings_a = _ring_{ev[0]}' + "".join(f' | add(_ring_{i})' for i in ev[1:]) + f' | {mat("shingle_a", SHINGLE_A, 0.0, 0.8)}')
    L(f'cone_rings_b = _ring_{od[0]}' + "".join(f' | add(_ring_{i})' for i in od[1:]) + f' | {mat("shingle_b", SHINGLE_B, 0.0, 0.8)}')
    L("")
    # --- E. House roof shingles (individual tiles, both slopes, 2 shades) ---
    L("# --- E. House roof shingles (individual tiles, 2 shades, staggered rows) ---")
    L("_tile_s = box(0.5, 0.35, 0.04) | rot(40.9, 0, 0)")
    L("_tile_n = box(0.5, 0.35, 0.04) | rot(-40.9, 0, 0)")
    # rows up the south slope: d along slope from the eave
    def _slope_rows(sign):
        rows = []
        d = 0.2
        while d < 3.9:
            y = sign * (-3.0 + d * 0.756)
            z = 6.0 + d * 0.655
            rows.append((y, z))
            d += 0.32
        return rows
    s_rows = _slope_rows(1)   # south: y negative
    n_rows = _slope_rows(-1)  # north: y positive (mirror)
    L("# south slope tiles")
    for j, (y, z) in enumerate(s_rows):
        xs = [-3.5 + (0.25 if j % 2 else 0.0) + 0.5 * k for k in range(14)]
        pos = [(x, y, z) for x in xs]
        L(_multi(f"_ts_{j}", "_tile_s", pos))
    L("# north slope tiles")
    for j, (y, z) in enumerate(n_rows):
        xs = [-3.5 + (0.25 if j % 2 else 0.0) + 0.5 * k for k in range(14)]
        pos = [(x, y, z) for x in xs]
        L(_multi(f"_tn_{j}", "_tile_n", pos))
    # merge south+north by shade into two exported parts
    n_s = len(s_rows)
    ev_s = [j for j in range(n_s) if j % 2 == 0]
    od_s = [j for j in range(n_s) if j % 2 == 1]
    L(f'roof_tiles_a = _ts_{ev_s[0]}' + "".join(f' | add(_ts_{j})' for j in ev_s[1:]) + "".join(f' | add(_tn_{j})' for j in ev_s) + f' | {mat("shingle_a", SHINGLE_A, 0.0, 0.8)}')
    L(f'roof_tiles_b = _ts_{od_s[0]}' + "".join(f' | add(_ts_{j})' for j in od_s[1:]) + "".join(f' | add(_tn_{j})' for j in od_s) + f' | {mat("shingle_b", SHINGLE_B, 0.0, 0.8)}')
    L(f'ridge_cap = cyl(0.15, 7.6, segs=16, axis="x") | move(0, 0, 8.6) | {mat("shingle_a", SHINGLE_A, 0.0, 0.8)}')
    L(f'fascia_s = box(7.6, 0.08, 0.18) | move(0, -3.02, 6.05) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'fascia_n = box(7.6, 0.08, 0.18) | move(0, 3.02, 6.05) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L("")
    # --- F. House ground floor: arched windows + door (front/back/east) ---
    L("# --- F. Ground floor: arched windows (glass + disc arch + sill) + door ---")
    # arched window: glass box + glass disc on top (lower half hidden in the box)
    def _arched_win(prefix, x, y, zc, w, h, facing):
        # facing: "s" (front, -Y), "n" (back, +Y), "e" (+X), "w" (-X)
        if facing in ("s", "n"):
            glass = f"box({f(w)}, 0.06, {f(h)})"
            disc = f'cyl({f(w / 2)}, 0.06, segs=16, axis="y")'
            sill = f"box({f(w + 0.2)}, 0.12, 0.08)"
        else:
            glass = f"box(0.06, {f(w)}, {f(h)})"
            disc = f'cyl({f(w / 2)}, 0.06, segs=16, axis="x")'
            sill = f"box(0.12, {f(w + 0.2)}, 0.08)"
        L(f'{prefix}_glass = {glass} | move{tup((x, y, zc))} | {mat("glass_dark", GLASS_DARK, 0.1, 0.15)}')
        L(f'{prefix}_arch = {disc} | move{tup((x, y, zc + h / 2))} | {mat("glass_dark", GLASS_DARK, 0.1, 0.15)}')
        L(f'{prefix}_sill = {sill} | move{tup((x, y, zc - h / 2 - 0.04))} | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    _arched_win("gf_win_f1", -2.0, -2.56, 1.5, 0.8, 1.3, "s")
    _arched_win("gf_win_f2", 2.0, -2.56, 1.5, 0.8, 1.3, "s")
    _arched_win("gf_win_b1", -2.0, 2.56, 1.5, 0.8, 1.3, "n")
    _arched_win("gf_win_b2", 2.0, 2.56, 1.5, 0.8, 1.3, "n")
    _arched_win("gf_win_e1", 3.56, 0, 1.5, 0.8, 1.3, "e")
    # front door (arched, wood planks + Z-brace + handle + step)
    L(f'door_frame = box(1.2, 0.1, 2.2) | move(0, -2.53, 1.1) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L(f'door_arch = cyl(0.5, 0.08, segs=16, axis="y") | move(0, -2.53, 2.2) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L(f'door_planks = box(0.24, 0.08, 1.9) | move(-0.36, -2.58, 0.95) | add(box(0.24, 0.08, 1.9), at=[(-0.12, -2.58, 0.95), (0.12, -2.58, 0.95), (0.36, -2.58, 0.95)]) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L(f'door_ledge = box(0.9, 0.04, 0.12) | move(0, -2.63, 0.4) | add(box(0.9, 0.04, 0.12), at=[(0, -2.63, 1.55)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'door_brace = box(1.6, 0.04, 0.12) | rot(0, -58.0, 0) | move(0, -2.63, 0.95) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'door_handle = sphere(0.05, segs=32) | move(0.32, -2.62, 1.0) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L(f'door_step = box(1.4, 0.5, 0.15) | move(0, -2.7, 0.075) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L("")
    # --- G. Upper floor timber frame + windows ---
    L("# --- G. Upper floor half-timber frame (rails, posts, braces) + windows ---")
    # rails (front/back)
    for yy, nm in ((-2.54, "f"), (2.54, "b")):
        L(f'timber_sill_{nm} = box(7.0, 0.12, 0.16) | move(0, {f(yy)}, 3.15) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
        L(f'timber_mid_{nm} = box(7.0, 0.1, 0.14) | move(0, {f(yy)}, 4.5) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
        L(f'timber_top_{nm} = box(7.0, 0.12, 0.16) | move(0, {f(yy)}, 5.85) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    # posts (front/back): 5 each
    post_x = [-3.4, -1.7, 0.0, 1.7, 3.4]
    L(_multi("timber_posts_f", "box(0.16, 0.1, 2.7)",
             [(x, -2.54, 4.5) for x in post_x], mat("timber_dark", TIMBER_DARK, 0.0, 0.85)))
    L(_multi("timber_posts_b", "box(0.16, 0.1, 2.7)",
             [(x, 2.54, 4.5) for x in post_x], mat("timber_dark", TIMBER_DARK, 0.0, 0.85)))
    # rails + posts on the gable ends (x = +-3.54)
    for xx, nm in ((-3.54, "w"), (3.54, "e")):
        L(f'timber_sill_{nm} = box(0.12, 5.0, 0.16) | move({f(xx)}, 0, 3.15) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
        L(f'timber_mid_{nm} = box(0.1, 5.0, 0.14) | move({f(xx)}, 0, 4.5) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
        L(f'timber_top_{nm} = box(0.12, 5.0, 0.16) | move({f(xx)}, 0, 5.85) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(_multi("timber_posts_w", "box(0.1, 0.16, 2.7)",
             [(-3.54, y, 4.5) for y in (-2.4, 0.0, 2.4)], mat("timber_dark", TIMBER_DARK, 0.0, 0.85)))
    L(_multi("timber_posts_e", "box(0.1, 0.16, 2.7)",
             [(3.54, y, 4.5) for y in (-2.4, 0.0, 2.4)], mat("timber_dark", TIMBER_DARK, 0.0, 0.85)))
    # diagonals: X-brace in bay 4 (front, x 1.7..3.4) and bay 1 (back, x -3.4..-1.7);
    # short spandrel diagonals above/below the windows in the other bays.
    L("# diagonals: X-braces + spandrel braces (front/back)")
    L(f'_diag = box(0.12, 0.08, 3.19) | rot(0, 32.2, 0)')
    L(f'_diag_m = box(0.12, 0.08, 3.19) | rot(0, -32.2, 0)')
    L(f'timber_x_f = _diag | move(2.55, -2.54, 4.5) | add(_diag_m, at=[(2.55, -2.54, 4.5)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'timber_x_b = _diag | move(-2.55, 2.54, 4.5) | add(_diag_m, at=[(-2.55, 2.54, 4.5)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'_sdiag = box(0.12, 0.08, 1.86) | rot(0, 66.2, 0)')
    L(f'_sdiag_m = box(0.12, 0.08, 1.86) | rot(0, -66.2, 0)')
    # spandrel braces above windows (front bays 1-3, back bays 2-4)
    for xc in (-2.55, -0.85, 0.85):
        L(f'timber_spand_f_{str(xc).replace("-", "m").replace(".", "_")} = _sdiag | move({f(xc)}, -2.54, 5.48) | add(_sdiag_m, at=[({f(xc)}, -2.54, 3.52)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    for xc in (-0.85, 0.85, 2.55):
        L(f'timber_spand_b_{str(xc).replace("-", "m").replace(".", "_")} = _sdiag | move({f(xc)}, 2.54, 5.48) | add(_sdiag_m, at=[({f(xc)}, 2.54, 3.52)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    # upper windows: front 3 (bays 1-3), back 3 (bays 2-4), gable ends 1 each
    # NOTE: glass + mullions sit OUTWARD of the frame (frame is a solid box and
    # would hide the glass if coplanar) — offset by 0.04 along the face normal.
    L("# upper windows (frame + glass + mullion + sill)")
    def _uf_win(prefix, x, y, zc, facing):
        # outward offset direction per facing
        ox, oy = 0.0, 0.0
        if facing == "f":
            oy = -0.04
        elif facing == "b":
            oy = 0.04
        elif facing == "e":
            ox = 0.04
        elif facing == "w":
            ox = -0.04
        if facing in ("f", "b"):
            frame = f"box(1.0, 0.1, 1.3)"
            glass = f"box(0.85, 0.06, 1.15)"
            mv = f"box(0.05, 0.04, 1.15)"
            mh = f"box(0.85, 0.04, 0.05)"
            sill = f"box(1.1, 0.12, 0.08)"
        else:
            frame = f"box(0.1, 1.0, 1.3)"
            glass = f"box(0.06, 0.85, 1.15)"
            mv = f"box(0.04, 0.05, 1.15)"
            mh = f"box(0.04, 0.85, 0.05)"
            sill = f"box(0.12, 1.1, 0.08)"
        L(f'{prefix}_frame = {frame} | move{tup((x, y, zc))} | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
        L(f'{prefix}_glass = {glass} | move{tup((x + ox, y + oy, zc))} | {mat("glass_dark", GLASS_DARK, 0.1, 0.15)}')
        L(f'{prefix}_mull_v = {mv} | move{tup((x + ox * 1.5, y + oy * 1.5, zc))} | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
        L(f'{prefix}_mull_h = {mh} | move{tup((x + ox * 1.5, y + oy * 1.5, zc))} | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
        L(f'{prefix}_sill = {sill} | move{tup((x, y, zc - 0.69))} | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    for i, xc in enumerate((-2.55, -0.85, 0.85)):
        _uf_win(f"uf_win_f{i+1}", xc, -2.56, 4.5, "f")
    for i, xc in enumerate((-0.85, 0.85, 2.55)):
        _uf_win(f"uf_win_b{i+1}", xc, 2.56, 4.5, "b")
    _uf_win("uf_win_e1", 3.56, 0, 4.5, "e")
    _uf_win("uf_win_w1", -3.56, 0, 4.5, "w")
    L("")
    # --- H. Gable infill triangles + timber (east/west) ---
    L("# --- H. Gable infill (cream triangle + centre post + diagonals) ---")
    L(f'gable_e = extrude2d([(0, -2.9), (2.5, 0), (0, 2.9)], 0, 0.08) | rot(0, -90, 0) | move(3.86, 0, 6.0) | {mat("plaster_cream", PLASTER_CREAM, 0.0, 0.9)}')
    L(f'gable_w = gable_e | mirror("x")')
    L(f'gable_post_e = box(0.12, 0.12, 2.5) | move(3.88, 0, 7.25) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'gable_post_w = box(0.12, 0.12, 2.5) | move(-3.88, 0, 7.25) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'_gdiag2 = box(0.12, 0.12, 3.83) | rot(-49.2, 0, 0)')
    L(f'_gdiag2_m = box(0.12, 0.12, 3.83) | rot(49.2, 0, 0)')
    L(f'gable_diag_e = _gdiag2 | move(3.88, -1.45, 7.25) | add(_gdiag2_m, at=[(3.88, 1.45, 7.25)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'gable_diag_w = _gdiag2 | move(-3.88, -1.45, 7.25) | add(_gdiag2_m, at=[(-3.88, 1.45, 7.25)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    # bargeboards along the gable edges
    L(f'_barge = box(0.08, 3.97, 0.15) | rot(40.9, 0, 0)')
    L(f'_barge_m = box(0.08, 3.97, 0.15) | rot(-40.9, 0, 0)')
    L(f'barge_e = _barge | move(3.82, -1.5, 7.3) | add(_barge_m, at=[(3.82, 1.5, 7.3)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'barge_w = _barge | move(-3.82, -1.5, 7.3) | add(_barge_m, at=[(-3.82, 1.5, 7.3)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L("")
    # --- I. Lean-to (front, over ground floor) ---
    L("# --- I. Lean-to roof + brackets (front) ---")
    L(f'lean_to = box(4.0, 1.3, 0.08) | rot(32.5, 0, 0) | move(0, -3.05, 2.65) | {mat("shingle_a", SHINGLE_A, 0.0, 0.8)}')
    L(f'lean_to_trim = box(4.0, 0.08, 0.12) | rot(32.5, 0, 0) | move(0, -3.68, 2.44) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'_lbracket = box(0.1, 0.1, 0.9) | rot(55.0, 0, 0)')
    L(f'lean_brackets = _lbracket | move(-1.5, -2.85, 2.5) | add(_lbracket, at=[(1.5, -2.85, 2.5)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L("")
    # --- J. Balcony (east gable end, upper floor) ---
    L("# --- J. Balcony (east gable end) ---")
    L(f'balcony_floor = box(0.9, 2.0, 0.1) | move(3.95, 0, 3.05) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L(f'balcony_posts = box(0.08, 0.08, 0.9) | move(4.35, -0.9, 3.55) | add(box(0.08, 0.08, 0.9), at=[(4.35, 0.9, 3.55), (4.35, 0, 3.55)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'balcony_rail_top = box(0.08, 2.0, 0.08) | move(4.35, 0, 4.0) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'balcony_rail_mid = box(0.06, 2.0, 0.06) | move(4.35, 0, 3.55) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'balcony_bracket = box(0.1, 0.1, 1.1) | rot(0, 45.0, 0) | move(3.8, -0.7, 2.6) | add(box(0.1, 0.1, 1.1), at=[(3.8, 0.7, 2.6)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L("")
    # --- K. Flag (front, angled out from the upper floor) ---
    L("# --- K. Flag pole + red flag ---")
    L(f'flag_pole = cyl(0.03, 2.2, segs=8) | rot(60.0, 0, 0) | move(2.5, -3.35, 6.05) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L(f'flag = box(0.7, 0.02, 0.4) | rot(0, 0, -8.0) | move(2.5, -4.28, 6.6) | {mat("flag_red", FLAG_RED, 0.0, 0.9)}')
    L(f'flag_tip = sphere(0.05, segs=16) | move(2.5, -4.32, 6.62) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L("")
    # --- L. Fence (front, low wooden, gap at the door path) ---
    L("# --- L. Front fence (low wood, gap at the door path) ---")
    L(_multi("fence_posts", "box(0.12, 0.12, 0.9)",
             [(x, -4.5, 0.45) for x in (-3.0, -1.8, -0.6, 0.6, 1.8, 3.0)],
             mat("wood_mid", WOOD_MID, 0.0, 0.8)))
    L(f'fence_rail_l = box(2.4, 0.08, 0.1) | move(-1.8, -4.5, 0.35) | add(box(2.4, 0.08, 0.1), at=[(-1.8, -4.5, 0.75)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L(f'fence_rail_r = box(2.4, 0.08, 0.1) | move(1.8, -4.5, 0.35) | add(box(2.4, 0.08, 0.1), at=[(1.8, -4.5, 0.75)]) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L("")
    # --- M. Chimney ---
    L("# --- M. Chimney (east roof slope) ---")
    L(f'chimney = box(0.5, 0.5, 1.6) | move(2.0, 0.8, 8.2) | {mat("stone", STONE, 0.0, 0.95)}')
    L(f'chimney_cap = box(0.65, 0.65, 0.1) | move(2.0, 0.8, 9.05) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L(f'chimney_pot = cyl(0.12, 0.3, segs=16) | move(2.0, 0.8, 9.25) | {mat("terra", TERRA, 0.0, 0.85)}')
    L("")

# ================================================================= PASS 3 — micro detail
def pass3(lines):
    L = lines.append
    L("# ===== PASS 3 — MICRO DETAIL (wear, variation, story props) =====")
    L("")
    # --- N. Tower base door (arched, front face) ---
    L("# --- N. Tower base door (arched, front face) ---")
    L(f'tower_door_frame = box(0.9, 0.1, 1.7) | move({f(TOWER_X)}, -1.44, 0.85) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L(f'tower_door_arch = cyl(0.4, 0.08, segs=16, axis="y") | move({f(TOWER_X)}, -1.44, 1.7) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L(f'tower_door = box(0.7, 0.06, 1.5) | move({f(TOWER_X)}, -1.48, 0.75) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L(f'tower_door_handle = sphere(0.04, segs=16) | move({f(TOWER_X + 0.22)}, -1.52, 0.8) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L(f'tower_door_step = box(1.0, 0.4, 0.12) | move({f(TOWER_X)}, -1.6, 0.06) | {mat("stone_dark", STONE_DARK, 0.0, 0.95)}')
    L("")
    # --- O. Stone repair patch + moss/dirt at the tower base and under eaves ---
    L("# --- O. Stone repair patch (lighter blocks) + moss at the base ---")
    L(_multi("tower_repair", "box(0.5, 0.08, 0.4)",
             [(TOWER_X - 0.3, -1.44, 1.2), (TOWER_X + 0.35, -1.44, 1.65),
              (TOWER_X - 0.1, -1.44, 2.1)],
             mat("stone_lt", STONE_LT, 0.0, 0.95)))
    L(_multi("moss_tower", "box(0.6, 0.06, 0.25)",
             [(TOWER_X - 0.6, -1.42, 0.15), (TOWER_X + 0.7, -1.42, 0.2),
              (TOWER_X, 1.42, 0.18)],
             mat("moss", MOSS, 0.0, 0.95)))
    L(_multi("moss_house", "box(0.8, 0.06, 0.2)",
             [(-2.5, -2.52, 0.12), (1.8, -2.52, 0.15), (2.5, 2.52, 0.12)],
             mat("moss", MOSS, 0.0, 0.95)))
    L("")
    # --- P. Accent shingles (warmer third shade, scattered — handmade variation) ---
    # NOTE: offset 0.02 outward along the roof normal so they sit proud of the
    # regular tiles (coplanar = z-fighting).
    L("# --- P. Accent shingles (third shade, scattered on the house roof) ---")
    accent_s = [(-2.0, -2.849 + 0.32 * 3 * 0.756 - 0.013, 6.131 + 0.32 * 3 * 0.655 + 0.015),
                (1.5, -2.849 + 0.32 * 6 * 0.756 - 0.013, 6.131 + 0.32 * 6 * 0.655 + 0.015),
                (0.25, -2.849 + 0.32 * 9 * 0.756 - 0.013, 6.131 + 0.32 * 9 * 0.655 + 0.015),
                (-0.75, -2.849 + 0.32 * 5 * 0.756 - 0.013, 6.131 + 0.32 * 5 * 0.655 + 0.015)]
    accent_n = [(x, -y, z) for (x, y, z) in accent_s]
    L(_multi("roof_accent_s", "_tile_s", accent_s, mat("shingle_c", SHINGLE_C, 0.0, 0.8)))
    L(_multi("roof_accent_n", "_tile_n", accent_n, mat("shingle_c", SHINGLE_C, 0.0, 0.8)))
    L("")
    # --- Q. Story props: barrel + hanging cloth under the lean-to ---
    L("# --- Q. Story props: barrel + hanging cloth ---")
    L(f'barrel_body = cyl(0.32, 0.75, segs=16) | move(-2.5, -3.2, 0.375) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L(f'barrel_band1 = cyl(0.34, 0.06, segs=16) | move(-2.5, -3.2, 0.2) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L(f'barrel_band2 = cyl(0.34, 0.06, segs=16) | move(-2.5, -3.2, 0.55) | {mat("metal_dark", METAL_DARK, 0.8, 0.4)}')
    L(f'barrel_lid = cyl(0.30, 0.05, segs=16) | move(-2.5, -3.2, 0.77) | {mat("wood_light", WOOD_LIGHT, 0.0, 0.8)}')
    L(f'hanging_cloth = box(1.2, 0.02, 0.9) | rot(8.0, 0, 0) | move(1.2, -3.3, 2.0) | {mat("cloth", CLOTH, 0.0, 0.9)}')
    L(f'cloth_rod = cyl(0.03, 1.3, segs=8, axis="x") | move(1.2, -3.28, 2.45) | {mat("timber_dark", TIMBER_DARK, 0.0, 0.85)}')
    L("")
    # --- R. Flower box on the balcony rail ---
    L("# --- R. Flower box on the balcony rail ---")
    L(f'flower_box = box(0.25, 0.9, 0.25) | move(4.35, 0, 4.12) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L(f'flower_1 = sphere(0.07, segs=16) | move(4.35, -0.3, 4.3) | {mat("flower_red", FLOWER_RED, 0.0, 0.8)}')
    L(f'flower_2 = sphere(0.06, segs=16) | move(4.35, 0.0, 4.32) | {mat("flower_yel", FLOWER_YEL, 0.0, 0.8)}')
    L(f'flower_3 = sphere(0.07, segs=16) | move(4.35, 0.3, 4.3) | {mat("flower_red", FLOWER_RED, 0.0, 0.8)}')
    L("")
    # --- S. Timber variation: two posts in a lighter wood (age / replacement) ---
    # NOTE: offset 0.015 outward so they sit proud of the dark posts beneath
    # (coplanar = z-fighting).
    L("# --- S. Timber variation (two lighter replacement posts, front) ---")
    L(f'timber_post_light_1 = box(0.16, 0.1, 2.7) | move(-1.7, -2.555, 4.5) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L(f'timber_post_light_2 = box(0.16, 0.1, 2.7) | move(1.7, 2.555, 4.5) | {mat("wood_mid", WOOD_MID, 0.0, 0.8)}')
    L("")

# ================================================================= main
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pass", type=int, default=3, choices=(1, 2, 3), dest="npass")
    ap.add_argument("--out", default=OUT)
    args = ap.parse_args()

    lines = []
    lines.append("# Medieval half-timbered tower house — built in Atello from Allen's reference.")
    lines.append("# Reference: 6 turntable views, storybook Tudor / German style.")
    lines.append("# Layout: front faces -Y. Tower west end (x=-4.7), house X -3.5..+3.5.")
    lines.append("# Passes (Senior 3D Artist skill): 1 blockout, 2 secondary, 3 micro detail.")
    lines.append("# Generated by gen_tower_house.py — see that file to regenerate.")
    lines.append("")
    if args.npass >= 1:
        pass1(lines)
    if args.npass >= 2:
        pass2(lines)
    if args.npass >= 3:
        pass3(lines)

    with open(args.out, "w") as fh:
        fh.write("\n".join(lines))
    print(f"wrote {args.out} (pass {args.npass}, {len(lines)} lines)")

if __name__ == "__main__":
    main()
