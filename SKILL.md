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
atello render script.atello --out preview.png      # software PNG preview, no GPU, no Blender
```

### Option B — MCP server (iterative modelling, persistent scene)
```bash
atello mcp                                         # stdio JSON-RPC 2.0 server
```
Tools (3): `eval` (run code, optional `out: ["part.glb"]`), `export` (`paths: [...]`), `inspect` (list parts, or `part: "name"` to drill in). The scene persists across calls.

## 2. Token-efficient workflow

1. **Batch the whole part into 1 `eval` call.** Write the complete part parametrically (scalars for shared dims, `array`/`add` for repeated elements) and pass `--out` to export in the same call.
2. **Verify from the stats, then render.** Check `V`/`F` counts, `bbox`/`size` and material names in the eval output. Then `atello render script.atello --out preview.png` and LOOK at the PNG — the software renderer (~60 ms for the lantern) shows the model upright, in correct colours (including per-instance `COLOR_0` palettes), with shadows and a metallic specular response, without Blender. It does not show procedural textures (those are in the GLB only), so it proves shape, colour and lighting, not final materials.
3. **Keep scenes clean.** Prefix helpers with `_` (`_tmp = ...`); they stay in the scene but are excluded from exports.

## 3. Atello-Pipe — the essentials

Z-up, metres, one statement per line, `#` comments. Full reference: `atello spec` or `SPEC.md`.

```text
base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
posts = box(0.03, 0.03, 0.45) | move(0.24, 0, 0.285)
      | add(box(0.03, 0.03, 0.45), at=[(-0.24, 0, 0.285), (0, 0.24, 0.285), (0, -0.24, 0.285)])
```

- **Primitives:** `box(sx, sy, sz)` · `cyl(r, h, segs=32, axis="z")` · `cone(r0, r1, h)` · `sphere(r)` · `extrude2d([(x,y), ...], z0, z1, holes=[...])` · `revolve([(r,z), ...], segs=32)` · `tube(points=[(x,y,z), ...], r=, segs=32)` · `arc(center=, radius=, tube_r=, a0=, a1=, segs=32)` · `text("...", size=0.2, depth=0.02)` (extruded lettering, built-in 5×7 font).
- **Ops:** `move(x, y, z)` · `rot(rx, ry, rz)` (degrees) · `scale(s)` / `scale(sx, sy, sz)` · `add(mesh, at=[...])` · `cut(mesh, at=)` / `intersect(mesh, at=)` / `union(mesh, at=)` · `array(n, step=(dx,dy,dz), colors=[(r,g,b), ...])` · `radial(n, radius=, axis="z", start=0, face_out=true, center=(x,y,z), colors=[...])` · `mirror("x"|"y"|"z")` · `mat("name", color=(r,g,b), metallic=, roughness=, texture="plaster"|"concrete"|"wood", emissive=(r,g,b))`.
- **Placement:** `at=(x,y,z)` moves a primitive; `z0=Z` rests its bottom at Z.
- **Scalars:** `n = 2 * 3 + 1` (numbers, `+ - * /`, `sqrt sin cos tan asin acos atan atan2 abs`, `pi`).
- **Booleans:** the operand may be a primitive, a part name, or a pipeline — `cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))` cuts a door opening. `cut` is deterministic (fixed in v0.3.0) — the same script evals to identical face counts every run — and per-vertex colours are preserved through all three booleans. Make cutters protrude past the target face (0.4 m cutter through a 0.3 m wall) as good practice. Inputs must be closed, watertight, outward-facing; output normals are flat/faceted.
- **Colour variation:** `array(..., colors=[c1, c2, c3])` cycles the palette per copy (stored as glTF `COLOR_0`, multiplies the material colour). Deterministic. The software renderer reads `COLOR_0`, so the palette shows in `atello render` previews as well as in the GLB.
- **Radial arrangement:** `radial(n, radius=, axis="z", start=0, face_out=true, center=(x,y,z), colors=[...])` places n copies around the axis line through `center` — copy i at angle `start + i*(360/n)`, at distance `radius` (default: the input mesh's current radial distance, so `groove | radial(12)` just works). `face_out` rotates each copy to face outward (default true); `colors=` cycles a palette per copy like `array colors=`.
- **Procedural textures:** `mat("name", ..., texture="plaster"|"concrete"|"wood")` assigns a procedural texture (generated in Rust, no external files) — embedded in the GLB as a base-colour + normal-map image pair, so it renders in Blender and standard glTF viewers. The software renderer does not sample textures (GLB only).
- **Emissive:** `mat("name", ..., emissive=(r,g,b))` makes a material glow — exported as glTF `emissiveFactor` (linear), and shown by the software renderer. Use for windows, lamps, signs.
- **Text:** `text("SAYUR", size=0.2, depth=0.02)` is real extruded geometry (built-in 5×7 bitmap font, no external font files). Origin at baseline/left edge; reads along +X, up +Z. Charset A–Z, 0–9, space, `-., / '!? ():; + =`; lowercase auto-uppercased.

## 4. Limits (v0.3.0 — do not work around, report as next steps)

- **CSG:** inputs must be closed, watertight, outward-facing; output normals are flat/faceted. `cut` is deterministic and preserves per-vertex colours (`COLOR_0`) since v0.3.0. Features thinner than ~0.2 mm are below the CSG epsilons. Curved cutters blow up face count (a 48-seg cylinder hole is ~4k faces).
- **Tube:** sharp corners pinch (a single 90° corner is visibly flattened — subdivide sharp corners); tube radius must stay small vs. local curvature radius and shortest segment length; corners beyond ~120° degrade visibly.
- **Renderer:** no transparency, no textures (textures are in the GLB only). Shadows, metallic response and `COLOR_0` are rendered since v0.3.0.
- **Extrude holes:** a hole touching the boundary at a single point, or in two separate places, is dropped; a hole with no visible bridge in a deeply concave outer polygon is dropped (no constructible polygon has triggered this path). Self-intersecting holes are dropped; corner doors and full-width doors work (fixed in v0.3.0).
- **Text:** the built-in font is 5×7 bitmap capitals only (A–Z, 0–9, space, `-., / '!? ():; + =`); no lowercase glyphs (auto-uppercased), no Unicode, no kerning.
