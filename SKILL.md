---
name: atello
description: Build, inspect and export procedural 3D models with Atello, a Muse-native Rust engine. Use whenever a task involves generating 3D props or parts (houses, lanterns, furniture, settlement assets), exporting .glb/.stl/.obj for Three.js, Blender or lonelyhue/Hues World, or scripting geometry for Muse. Atello is mesh-based and token-efficient: write one parametric Atello-Pipe script, eval it, verify from the stats, export once.
---

# Atello — Muse-Native Procedural 3D Skill

Atello is a from-scratch Rust engine built for Muse. It evaluates a compact pipe language (`Atello-Pipe`) into indexed triangle meshes in under a millisecond, with zero GPU required. It is mesh-based, not a B-rep CAD kernel: primitives, extrude and revolve produce meshes, and `add` merges them.

## 1. Choose your interface

### Option A — CLI (single-shot, preferred for one-off builds)
```bash
atello spec                                        # print the compact language spec
atello eval script.atello --out part.glb           # build + stats + export (.glb/.stl/.obj)
atello eval - --out part.glb < script.atello       # read the script from stdin
```

### Option B — MCP server (iterative modelling, persistent scene)
```bash
atello mcp                                         # stdio JSON-RPC 2.0 server
```
Tools (3): `eval` (run code, optional `out: ["part.glb"]`), `export` (`paths: [...]`), `inspect` (list parts, or `part: "name"` to drill in). The scene persists across calls.

## 2. Token-efficient workflow

1. **Batch the whole part into 1 `eval` call.** Write the complete part parametrically (scalars for shared dims, `array`/`add` for repeated elements) and pass `--out` to export in the same call.
2. **Verify from the stats, not by re-rendering.** Check `V`/`F` counts, `bbox`/`size` and material names in the eval output. Atello v1 has no software renderer — preview the exported `.glb` in your viewer instead.
3. **Keep scenes clean.** Prefix helpers with `_` (`_tmp = ...`); they stay in the scene but are excluded from exports.

## 3. Atello-Pipe — the essentials

Z-up, metres, one statement per line, `#` comments. Full reference: `atello spec` or `SPEC.md`.

```text
base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
posts = box(0.03, 0.03, 0.45) | move(0.24, 0, 0.285)
      | add(box(0.03, 0.03, 0.45), at=[(-0.24, 0, 0.285), (0, 0.24, 0.285), (0, -0.24, 0.285)])
```

- **Primitives:** `box(sx, sy, sz)` · `cyl(r, h, segs=32, axis="z")` · `cone(r0, r1, h)` · `sphere(r)` · `extrude2d([(x,y), ...], z0, z1)` · `revolve([(r,z), ...], segs=32)`.
- **Ops:** `move(x, y, z)` · `rot(rx, ry, rz)` (degrees) · `scale(s)` / `scale(sx, sy, sz)` · `add(mesh, at=[...])` · `array(n, step=(dx,dy,dz))` · `mirror("x"|"y"|"z")` · `mat("name", color=(r,g,b), metallic=, roughness=)`.
- **Placement:** `at=(x,y,z)` moves a primitive; `z0=Z` rests its bottom at Z.
- **Scalars:** `n = 2 * 3 + 1` (numbers, `+ - * /`, `sqrt sin cos tan asin acos atan atan2 abs`, `pi`).

## 4. Limits (v1 — do not work around, report as next steps)

- **No boolean cut/intersect.** `add` merges meshes; there is no CSG subtraction yet. Design parts additively (overlapping solids are fine for export).
- **No tube/arc sweep.** `arc_tube`/`tube` do not exist yet; approximate handles with `revolve` or thin boxes.
- **No software renderer.** No `.png` preview from Atello itself; verify via the stats + the exported `.glb` in a viewer.
- **No `extrude2d` holes.** Profiles are single closed polygons.
