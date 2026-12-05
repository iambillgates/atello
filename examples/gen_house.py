#!/usr/bin/env python3
"""Generate house.atello from forma v4 (house.forma).

Atello v1 has no loops / booleans, so brick/tile layouts are computed here
and emitted as explicit `add(..., at=[...])` position lists.
Omission rule (per task): a brick is omitted if its centre falls inside an
opening AND its row z-extent (centre +- 0.12) overlaps the opening z-range.
Bounds are inclusive: a centre exactly on an opening edge counts as inside.
"""
import os

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "house.atello")

def f(v):
    s = f"{v:.3f}".rstrip("0").rstrip(".")
    return "0" if s in ("", "-0") else s

def tup(p):
    return f"({f(p[0])}, {f(p[1])}, {f(p[2])})"

# ---------------------------------------------------------------- bricks
EVEN_Z = [0.48, 1.00, 1.52, 2.04, 2.56]
ODD_Z  = [0.74, 1.26, 1.78, 2.30, 2.82]

def overlaps(zc, zlo, zhi):
    return (zc - 0.12) < zhi and (zc + 0.12) > zlo

def front_omitted(x, z):
    # door: x -0.55..0.55, z 0..2.1 ; windows: x +-1.1..2.1, z 1.1..2.3
    if -0.55 <= x <= 0.55 and overlaps(z, 0.0, 2.1):
        return True
    if (1.1 <= x <= 2.1 or -2.1 <= x <= -1.1) and overlaps(z, 1.1, 2.3):
        return True
    return False

def side_omitted(y, z):
    # side window: y -0.5..0.5, z 1.1..2.3
    return -0.5 <= y <= 0.5 and overlaps(z, 1.1, 2.3)

def front_back_bricks():
    """Return dict: part -> (full positions, half positions)."""
    parts = {}
    # even rows, front (openings) and back (solid)
    for wall, y, omit in (("front", -2.0, front_omitted), ("back", 2.0, None)):
        full, half = [], []
        for z in EVEN_Z:
            for i in range(10):
                x = -2.25 + 0.5 * i
                if omit and omit(x, z):
                    continue
                full.append((x, y, z))
        parts[f"bricks_E_{wall}"] = (full, half)
    # odd rows: 9 full + half-bricks at +-2.38
    for wall, y, omit in (("front", -2.0, front_omitted), ("back", 2.0, None)):
        full, half = [], []
        for z in ODD_Z:
            for i in range(9):
                x = -2.0 + 0.5 * i
                if omit and omit(x, z):
                    continue
                full.append((x, y, z))
            half.append((-2.38, y, z))
            half.append((2.38, y, z))
        parts[f"bricks_O_{wall}"] = (full, half)
    return parts

def side_bricks():
    """+X side only (mirror trick gives -X). Return (even, odd) full/half lists."""
    even_full, even_half = [], []
    for z in EVEN_Z:
        for i in range(8):
            y = -1.75 + 0.5 * i
            if side_omitted(y, z):
                continue
            even_full.append((2.5, y, z))
    odd_full, odd_half = [], []
    for z in ODD_Z:
        for i in range(7):
            y = -1.5 + 0.5 * i
            if side_omitted(y, z):
                continue
            odd_full.append((2.5, y, z))
        odd_half.append((2.5, -1.88, z))
        odd_half.append((2.5, 1.88, z))
    return (even_full, even_half), (odd_full, odd_half)

def brick_part(name, full, half, brick, halfbrick, mat):
    """One statement: first full brick via move, rest via add()."""
    assert full, f"{name}: no full bricks left"
    first, rest = full[0], full[1:]
    line = f"{name} = {brick} | move{tup(first)}"
    if rest:
        line += f" | add({brick}, at=[{', '.join(tup(p) for p in rest)}])"
    if half:
        line += f" | add({halfbrick}, at=[{', '.join(tup(p) for p in half)}])"
    line += f" | {mat}"
    return line

MAT_BRICK_A = 'mat("brick_a", color=(0.6, 0.36, 0.25), metallic=0.0, roughness=0.95)'
MAT_BRICK_B = 'mat("brick_b", color=(0.47, 0.28, 0.19), metallic=0.0, roughness=0.95)'

lines = []
lines.append("# European house — ported from forma v4 (house.forma) to Atello-Pipe 0.1.")
lines.append("# Bricks: individual running-bond bricks; openings handled by OMISSION")
lines.append("# (atello v1 has no boolean cut). Brick/tile position lists were emitted")
lines.append("# by gen_house.py — see that file to regenerate.")
lines.append("")
lines.append('# --- CORE: dark mortar wall, bricks sit proud of it ---')
lines.append('core = box(5.0, 4.0, 3.0) | move(0, 0, 1.5) | mat("mortar_dark", color=(0.32, 0.29, 0.25), metallic=0.0, roughness=0.95)')
lines.append("")
lines.append("# --- BRICK WALLS: brick 0.48 x 0.1 x 0.24, pitch 0.5 x 0.26, running bond ---")
lines.append("_brick = box(0.48, 0.1, 0.24)")
lines.append("_half = box(0.24, 0.1, 0.24)")
lines.append("_brickS = box(0.1, 0.48, 0.24)")
lines.append("_halfS = box(0.1, 0.24, 0.24)")

fb = front_back_bricks()
for name, mat in (("bricks_E_front", MAT_BRICK_A), ("bricks_O_front", MAT_BRICK_B),
                  ("bricks_E_back", MAT_BRICK_A), ("bricks_O_back", MAT_BRICK_B)):
    full, half = fb[name]
    lines.append(brick_part(name, full, half, "_brick", "_half", mat))

(se_full, se_half), (so_full, so_half) = side_bricks()
lines.append(brick_part("_se_px", se_full, se_half, "_brickS", "_halfS", MAT_BRICK_A).replace("_se_px = ", "_se_px = ", 1))
# strip mat from the +X local (material applied once on the merged part)
lines[-1] = lines[-1].rsplit(" | " + MAT_BRICK_A, 1)[0]
lines.append("_se_nx = _se_px | mirror(\"x\")")
lines.append(f"bricks_SE = _se_px | add(_se_nx) | {MAT_BRICK_A}")
lines.append(brick_part("_so_px", so_full, so_half, "_brickS", "_halfS", MAT_BRICK_B))
lines[-1] = lines[-1].rsplit(" | " + MAT_BRICK_B, 1)[0]
lines.append("_so_nx = _so_px | mirror(\"x\")")
lines.append(f"bricks_SO = _so_px | add(_so_nx) | {MAT_BRICK_B}")
lines.append("")
lines.append("# --- PLINTH: one course of individual stone blocks, proud of the brick face ---")
lines.append("_pblock = box(0.49, 0.2, 0.36)")
lines.append("_pblockS = box(0.2, 0.49, 0.36)")
lines.append("_plinth_f = _pblock | array(10, step=(0.51, 0, 0)) | move(-2.295, -2.0, 0.18)")
lines.append('_plinth_f_m = _plinth_f | mirror("y")')
lines.append('plinth_fb = _plinth_f | add(_plinth_f_m) | mat("stone_grey", color=(0.62, 0.62, 0.60), metallic=0.0, roughness=0.95)')
lines.append("_plinth_s = _pblockS | array(8, step=(0, 0.5, 0)) | move(2.5, -1.75, 0.18)")
lines.append('_plinth_s_m = _plinth_s | mirror("x")')
lines.append('plinth_sides = _plinth_s | add(_plinth_s_m) | mat("stone_dark", color=(0.55, 0.55, 0.53), metallic=0.0, roughness=0.95)')
lines.append("")
lines.append("# --- ROOF: slab, fascia, 226 tiles, ridge ---")
lines.append('roof = extrude2d([(-2.75, 0), (2.75, 0), (0, 1.6)], 0, 4.4) | rot(90, 0, 0) | move(0, 2.2, 3.0) | mat("roof_terracotta", color=(0.62, 0.30, 0.20), metallic=0.0, roughness=0.85)')
lines.append('fascia = box(0.08, 4.5, 0.18) | move(2.78, 0, 3.02) | add(box(0.08, 4.5, 0.18), at=[(-2.78, 0, 3.02)]) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append("_tile = box(0.5, 0.32, 0.04) | rot(0, 30.2, 0)")
lines.append("_row_even = _tile | array(13, step=(0, 0.34, 0))")
lines.append("_row_odd = _tile | array(12, step=(0, 0.34, 0))")
lines.append("_tiles_px_even = _row_even | move(2.604, -2.03, 3.097) | add(_row_even, at=[(2.019, -2.03, 3.483), (1.434, -2.03, 3.869), (0.849, -2.03, 4.255), (0.264, -2.03, 4.641)])")
lines.append("_tiles_px_odd = _row_odd | move(2.311, -1.86, 3.29) | add(_row_odd, at=[(1.726, -1.86, 3.676), (1.141, -1.86, 4.062), (0.556, -1.86, 4.448)])")
lines.append('_tiles_nx_even = _tiles_px_even | mirror("x")')
lines.append('tiles_even = _tiles_px_even | add(_tiles_nx_even) | mat("terra_a", color=(0.62, 0.30, 0.20), metallic=0.0, roughness=0.9)')
lines.append('_tiles_nx_odd = _tiles_px_odd | mirror("x")')
lines.append('tiles_odd = _tiles_px_odd | add(_tiles_nx_odd) | mat("terra_b", color=(0.55, 0.26, 0.17), metallic=0.0, roughness=0.9)')
lines.append('ridge_cap = cyl(0.15, 4.4, segs=16, axis="y") | move(0, 0, 4.62) | mat("roof_terracotta", color=(0.62, 0.30, 0.20), metallic=0.0, roughness=0.85)')
lines.append("")
lines.append("# --- DOOR (front; planks shifted out so they clear the brick face at y=-2.05) ---")
lines.append('door_frame = box(1.1, 0.1, 2.1) | move(0, -2.03, 1.05) | mat("wood_light", color=(0.65, 0.50, 0.32), metallic=0.0, roughness=0.8)')
lines.append("_door_plank = box(0.2, 0.08, 1.9)")
lines.append('door_planks_light = _door_plank | move(-0.33, -2.06, 0.95) | add(_door_plank, at=[(0.11, -2.06, 0.95)]) | mat("wood_light", color=(0.65, 0.50, 0.32), metallic=0.0, roughness=0.8)')
lines.append('door_planks_dark = _door_plank | move(-0.11, -2.06, 0.95) | add(_door_plank, at=[(0.33, -2.06, 0.95)]) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append('door_ledge = box(0.9, 0.04, 0.12) | move(0, -2.11, 0.35) | add(box(0.9, 0.04, 0.12), at=[(0, -2.11, 1.55)]) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append('door_brace = box(1.9, 0.04, 0.12) | rot(0, -64.6, 0) | move(0, -2.11, 0.95) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append('door_handle = sphere(0.05, segs=48) | move(0.32, -2.09, 0.95) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)')
lines.append('step = box(1.2, 0.4, 0.15) | move(0, -2.15, 0.075) | mat("stone_grey", color=(0.62, 0.62, 0.60), metallic=0.0, roughness=0.95)')
lines.append("")
lines.append("# --- WINDOWS front (glass + shutters + mullions shifted out past the brick face) ---")
lines.append('win_frame_front = box(1.0, 0.1, 1.2) | move(1.6, -2.03, 1.7) | add(box(1.0, 0.1, 1.2), at=[(-1.6, -2.03, 1.7)]) | mat("wood_light", color=(0.65, 0.50, 0.32), metallic=0.0, roughness=0.8)')
lines.append('win_glass_front = box(0.8, 0.06, 1.0) | move(1.6, -2.07, 1.7) | add(box(0.8, 0.06, 1.0), at=[(-1.6, -2.07, 1.7)]) | mat("glass_warm", color=(1.0, 0.85, 0.5), metallic=0.0, roughness=0.2)')
lines.append("_shut_slat = box(0.35, 0.05, 0.22)")
lines.append("_shut_row = _shut_slat | array(4, step=(0, 0, 0.26))")
lines.append('shutters = _shut_row | move(1.005, -2.08, 1.31) | add(_shut_row, at=[(2.195, -2.08, 1.31), (-1.005, -2.08, 1.31), (-2.195, -2.08, 1.31)]) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append('mullion_v = box(0.05, 0.02, 1.0) | move(1.6, -2.11, 1.7) | add(box(0.05, 0.02, 1.0), at=[(-1.6, -2.11, 1.7)]) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append('mullion_h = box(0.8, 0.02, 0.05) | move(1.6, -2.11, 1.7) | add(box(0.8, 0.02, 0.05), at=[(-1.6, -2.11, 1.7)]) | mat("dark_wood", color=(0.32, 0.22, 0.14), metallic=0.0, roughness=0.8)')
lines.append('win_sill_front = box(1.1, 0.12, 0.08) | move(1.6, -2.06, 1.06) | add(box(1.1, 0.12, 0.08), at=[(-1.6, -2.06, 1.06)]) | mat("stone_grey", color=(0.62, 0.62, 0.60), metallic=0.0, roughness=0.95)')
lines.append("")
lines.append("# --- WINDOWS sides (glass shifted out past the brick face at x=+-2.55) ---")
lines.append('win_frame_side = box(0.1, 1.0, 1.2) | move(2.53, 0, 1.7) | add(box(0.1, 1.0, 1.2), at=[(-2.53, 0, 1.7)]) | mat("wood_light", color=(0.65, 0.50, 0.32), metallic=0.0, roughness=0.8)')
lines.append('win_glass_side = box(0.06, 0.8, 1.0) | move(2.57, 0, 1.7) | add(box(0.06, 0.8, 1.0), at=[(-2.57, 0, 1.7)]) | mat("glass_warm", color=(1.0, 0.85, 0.5), metallic=0.0, roughness=0.2)')
lines.append('win_sill_side = box(0.12, 1.1, 0.08) | move(2.56, 0, 1.06) | add(box(0.12, 1.1, 0.08), at=[(-2.56, 0, 1.06)]) | mat("stone_grey", color=(0.62, 0.62, 0.60), metallic=0.0, roughness=0.95)')
lines.append("")
lines.append("# --- CHIMNEY ---")
lines.append('chimney = box(0.5, 0.5, 1.2) | move(1.5, 0, 4.3) | mat("stone_grey", color=(0.62, 0.62, 0.60), metallic=0.0, roughness=0.95)')
lines.append('chimney_cap = box(0.65, 0.65, 0.1) | move(1.5, 0, 4.95) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)')
lines.append('chimney_pot = cyl(0.12, 0.25, segs=48) | move(1.5, 0, 5.12) | mat("roof_terracotta", color=(0.62, 0.30, 0.20), metallic=0.0, roughness=0.85)')
lines.append("")

with open(OUT, "w") as fh:
    fh.write("\n".join(lines))

# --- counts for the report ---
n_full = sum(len(v[0]) for v in fb.values())
n_half = sum(len(v[1]) for v in fb.values())
n_full += 2 * (len(se_full) + len(so_full))
n_half += 2 * (len(se_half) + len(so_half))
print(f"wrote {OUT}")
print(f"bricks: {n_full} full + {n_half} half = {n_full + n_half} total")
for name, (full, half) in fb.items():
    print(f"  {name}: {len(full)} full + {len(half)} half")
print(f"  bricks_SE (+X side): {len(se_full)} full + {len(se_half)} half (x2 via mirror)")
print(f"  bricks_SO (+X side): {len(so_full)} full + {len(so_half)} half (x2 via mirror)")
print(f"tiles: {5*13*2 + 4*12*2} (even {5*13*2} + odd {4*12*2})")
