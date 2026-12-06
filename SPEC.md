# Atello-Pipe 0.3 — Language Spec

The full reference for the Atello-Pipe language. `atello spec` prints the same text.

```
Atello-Pipe 0.3 — compact spec (Z-up, metres, one statement per line, # comments)

STATEMENTS
  name = expr | op | op        # a part (exported unless name starts with _)
  n = 2 * 3 + 1                # scalar: numbers, + - * /, sqrt sin cos tan asin acos atan atan2 abs, pi
  _tmp = ...                   # local: kept in scene, excluded from exports

PRIMITIVES (centred at origin unless placed)
  box(sx, sy, sz, at=, z0=)
  cyl(r, h, segs=32, axis="z", at=, z0=)      # axis "x" | "y" | "z"
  cone(r0, r1, h, segs=32, axis="z", at=, z0=) # r0 bottom, r1 top
  sphere(r, segs=32, at=, z0=)
  extrude2d([(x,y), ...], z0, z1, holes=[[(x,y), ...], ...])  # holes cut through (v2)
  revolve([(r,z), ...], segs=32)              # lathe profile bottom->top, r=0 auto-closes
  tube(points=[(x,y,z), ...], r=, segs=32)    # sweep a circle along a polyline (v2)
  arc(center=(x,y,z), radius=, tube_r=, a0=, a1=, segs=32)  # sweep along an arc in the XY plane, degrees (v2)
  text("...", size=0.2, depth=0.02)   # extruded lettering, built-in 5x7 font (v0.3.0)

OPERATIONS (pipeline stages after the primitive)
  move(x, y, z) | rot(rx, ry, rz)             # rot in degrees
  scale(s) | scale(sx, sy, sz)
  add(mesh, at=[(x,y,z), ...])                # merge mesh (or copies at positions)
  cut(mesh, at=) | intersect(mesh, at=) | union(mesh, at=)  # booleans (v2); mesh may be a pipeline, e.g. cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))
  array(n, step=(dx,dy,dz), colors=[(r,g,b), ...])  # n copies total along step; colors= cycles a palette per copy (v2)
  radial(n, radius=, axis="z", start=0, face_out=true, center=(x,y,z), colors=[(r,g,b), ...])  # n copies around the axis line through center (v0.3.0)
  mirror("x" | "y" | "z")
  mat("name", color=(r,g,b), metallic=0.0, roughness=0.8, texture="plaster"|"concrete"|"wood", emissive=(r,g,b))  # texture + emissive (v0.3.0)

PLACEMENT
  at=(x,y,z) moves a primitive; z0=Z rests its bottom at Z.
  All colours are 0..1 floats (sRGB). Per-vertex colours (array colors=) multiply the material colour.

EXAMPLE — garden lantern (~0.83 m tall, v2: with its arc handle)
  base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
  glass = cone(0.24, 0.18, 0.45) | move(0, 0, 0.285) | mat("glass_amber", color=(0.95, 0.62, 0.15), metallic=0.0, roughness=0.3)
  glow = sphere(0.10) | move(0, 0, 0.28) | mat("glow", color=(1.0, 0.8, 0.35), metallic=0.0, roughness=0.2)
  handle = arc(center=(0, 0, 0), radius=0.24, tube_r=0.015, a0=0, a1=180, segs=24) | rot(90, 0, 0) | move(0, 0, 0.53) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)

NOTES (v0.3.0)
  - Mesh-based engine: `add` merges meshes; `cut` / `intersect` / `union` are mesh CSG (inputs must be closed, watertight, outward-facing; output normals are flat/faceted; deterministic since v0.3.0, and per-vertex colours are preserved; see src/csg.rs for limits).
  - `atello eval script.atello --out part.glb` builds + exports; `--out` also takes .stl / .obj.
  - `atello render script.atello --out preview.png [--width 800 --height 800]` renders a software PNG preview (no GPU, no Blender) — reads COLOR_0, renders shadows + metallic (v0.3.0); textures are not shown by the renderer (they are in the GLB).
  - `atello mcp` starts the stdio MCP server (tools: eval, export, inspect).
  - Procedural textures (`texture="plaster"|"concrete"|"wood"`) and emissive (`emissive=(r,g,b)`) are set on `mat()` and embedded in the GLB; `text("...")` is real extruded geometry; `radial(n, ...)` arranges copies around a centre.
```

## v2 features in detail

### Boolean cut / intersect / union (`src/csg.rs`)
- `wall = box(4, 0.3, 3) | move(0, 0, 1.5) | cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))` — cuts a real door opening through the wall.
- The operand may be a primitive, a part name, or a full pipeline (`box(...) | move(...) | rot(...)`). An optional `at=(x,y,z)` (or a list) translates the cutter before the operation.
- Method: polygon-split + probe classification (Goldfeather-style, no BSP tree). Inputs must be closed, watertight, outward-facing. Output normals are flat (faceted) — smooth surfaces come out flat-shaded, which is what guarantees stored normals match geometric normals exactly.
- Limits: features thinner than ~0.2 mm are below the probe/weld epsilons; curved cutters blow up face count (a 48-seg cylinder hole is ~4k faces) — volume and watertightness stay exact. (Fixed in v0.3.0: `cut` is now deterministic — the same script evals to identical face counts every run — coplanar-face `intersect`/`union` no longer leaves a duplicate coincident triangle, and per-vertex colours (`COLOR_0`) are preserved through all three booleans. See "CSG determinism fix (v0.3.0)" below.)
- Demo: `examples/bool_opening.atello` (wall with door + window, volume 2.58).

### Tube / arc sweep (`src/tube.rs`)
- `tube(points=[(x,y,z), ...], r=, segs=)` — sweep a circle along a polyline. `arc(center=, radius=, tube_r=, a0=, a1=, segs=)` — sweep along a circular arc in the XY plane (angles in degrees); rotate into place with `rot`.
- Method: parallel-transport (rotation-minimising) frames, so the tube never twists around its centreline; closed loops distribute the holonomy residual evenly so the seam closes with no twist step.
- Limits: sharp corners pinch (a single 90° corner is visibly flattened, 0.707 area factor at the joint — subdivide sharp corners); tube radius must stay small vs. local curvature radius and shortest segment length, or neighbouring rings intersect; corners beyond ~120° degrade visibly.
- Demo: `examples/tube_handle.atello` (lantern + arc handle, barrel + stave groove).

### Software renderer (`src/render.rs`)
- `atello render script.atello --out preview.png [--width 800 --height 800]` — renders a PNG preview without Blender or a GPU. Isometric camera, Lambert shading, warm key + cool fill, light-cream background, sRGB-correct colours.
- The lantern renders in ~60 ms at 800×800; the settlement house (~15k faces) in ~80 ms.
- Limits: no transparency, no textures (textures are in the GLB; use a GLB viewer to see them). (Fixed in v0.3.0: the renderer now reads per-vertex colours (`COLOR_0`), renders shadows from a 512×512 shadow map, and shades metallic parts with a Blinn-Phong specular highlight. See "Renderer: COLOR_0, shadows, metallic (v0.3.0)" below.)
- Demo: `atello render examples/lantern.atello --out lantern.png`.

### Extrude with holes (`src/holes.rs`)
- `extrude2d([(x,y), ...], z0, z1, holes=[[(x,y), ...], ...])` — cuts hole polygons through the extrusion (window/door openings). Holes may be CW or CCW. A hole sharing a run of edges with the outer boundary (like a door whose bottom edge lies on the wall's bottom edge) is notch-merged, so no wall is generated under the door.
- Method: bridge each hole to the boundary + ear-clip, with an area/topology verification safety net (a bad bridge drops the hole rather than corrupting the mesh).
- Limits: a hole touching the boundary at a single point, or in two separate places, is dropped; a hole with no visible bridge in a deeply concave outer polygon is dropped (no constructible polygon has triggered this path — it is defensive dead code in practice). (Fixed in v0.3.0: self-intersecting holes are now detected and dropped instead of silently kept; a hole sharing a run of edges with the boundary now works even when the run spans consecutive outer edges — corner doors and full-width doors are no longer dropped. See "Extrude holes verified + fixed (v0.3.0)" below.)
- Demo: `examples/extrude_holes.atello` (4×3 wall with door + two windows, volume 1.76).

### Per-instance colour variation (v2)
- `array(n, step=..., colors=[(r,g,b), ...])` — cycles the palette over the copies (copy i gets `palette[i % len]`), stored as per-vertex colours (glTF `COLOR_0`, which multiplies the material colour). Deterministic.
- Demo: `examples/array_colors.atello` (6 bricks in 3 shades, 9 tiles in 2 shades). The software renderer reads `COLOR_0` since v0.3.0, so the palette shows in `atello render` previews as well as in the GLB.

### EPIPE fix (v2)
- CLI output no longer panics on a broken pipe (`atello eval ... | head -1` exits 0). All stdout writes in `src/main.rs` go through helpers that exit quietly on `BrokenPipe`.

### Sphere pole fix (v2, found by the renderer)
- `geom.rs` `sphere_mesh` had inverted pole conditions in v1: each pole emitted the degenerate triangle and skipped the real cap, so every sphere had a hole at both poles (visible as a tiny white dot on the lantern finial). Fixed: the conditions are swapped; spheres are now watertight with no degenerate triangles (verified at segs 8/16/32).

## v0.3.0 updates in detail

### CSG determinism fix (v0.3.0)
- Root cause (two causes, both proven): (1) `merge_polys` built its edge map as a `HashMap` and iterated `map.values()` — Rust's `HashMap` seeds per instance, so merge order varied run to run. (2) Greedy merging created pinched (non-simple) polygons (a repeated vertex) on fragmented CSG output; ear clipping stalled on them and the old code silently dropped the remaining vertices.
- Fix (`src/csg.rs`, `src/mesh.rs`): `BTreeMap` for deterministic merge order; `shares_extra_vertex` skips merges that would pinch a polygon; canonical triangulation (`triangulate_mapped`, rotated to the lexicographically smallest point so both sides of a coplanar patch agree) with a `find_diagonal` fallback that splits a stalled polygon instead of dropping triangles; two-probe classification for `union` (coplanar fix); per-vertex colours are preserved through CSG (`lerp_color` at split points, merges never cross a colour boundary).
- Proof: the minimal repro (9×0.3×2.9 wall, 3 window cuts) evals to **136 faces / 160 verts, volume 6.3450 exact, 10/10 runs identical** (was 129–138 faces, volume 2.96–9.80). The cottage script (16 `cut` openings) re-evals to **326 parts / 27,011 verts / 11,708 faces, 10/10 identical**. Rasterization coverage: zero uncovered cells (was 109–1455). Regression tests in `tests/csg.rs` (14 total).

### Renderer: COLOR_0, shadows, metallic (v0.3.0)
- `src/render.rs`: a 512×512 orthographic shadow map built from the key-light direction (slope-scaled bias); per-vertex colours are interpolated and multiplied by the material albedo in linear space; metallic parts get a Blinn-Phong specular highlight with diffuse scaled by (1 − metallic). For `metallic = 0` unshadowed pixels the math is exactly the old Lambert formula.
- Proof (pixel-verified): cottage roof 33,350 near-white pixels → **0 near-white / 89,159 dark-grey pixels** (3 shades visible); `array_colors` 31,240 near-white → **0 near-white / 46,885 warm pixels**; no-colours vs all-white-colours byte-identical. Shadow: **506 grey shadow pixels** (sample shadowed ground pixel (140,142,144) vs (214,212,208) unshadowed). Metallic vs rough gold spheres: metallic half mean luminance 3 with a 146 highlight spot vs rough half mean 144. 5 new tests in `tests/render.rs` (10 total).

### Extrude holes verified + fixed (v0.3.0)
- 9 cases tested; 2 real bugs found and fixed in `src/holes.rs`: (1) self-intersecting holes with non-zero signed area were silently kept (a bowtie gave volume 2.22 instead of the plain wall 2.4); a new `is_self_intersecting()` drops them at normalisation. (2) `try_notch_merge` required every shared hole edge to lie on one outer edge, so corner doors and full-width doors were dropped; the shared run may now span consecutive outer edges (corner door 1.9600/20 faces, full-width door 0.8000/12).
- `tests/holes.rs` 8 → **24 tests**; `tests/stress_holes.rs` `check()` now asserts (was print-only).
- Demo: `examples/extrude_holes.atello`.

### Procedural textures + emissive (v0.3.0)
- `mat("name", color=(r,g,b), metallic=, roughness=, texture="plaster"|"concrete"|"wood", emissive=(r,g,b))` — `texture=` selects a procedural material; `emissive=` is an sRGB colour (exported as glTF `emissiveFactor` in linear space, omitted when black). Unknown texture name is a script error.
- `src/texture.rs`: three procedural kinds — plaster (mottling + fine grain), concrete (blotches + grain + drip streaks + speckles), wood (anisotropic grain + growth-ring lines); value-noise fBm with a wrapping lattice (seamless tiling); each kind emits two 256×256 PNGs (near-white base-colour + a normal map derived from the same heightfield); UVs in metres (one tile per metre). No external asset dependency.
- GLB export (`src/export.rs`): each used kind contributes two textures sharing one sampler (repeat wrap); the material JSON gets `baseColorTexture` + `normalTexture`; `images`/`textures`/`samplers` are omitted when no textures are used.
- Proof: cottage GLB 1,718,820 B, 4 images (plaster/wood colour+normal), **193 materials with baseColorTexture+normalTexture**; shophouse 2,108,372 B, 4 images (concrete/wood), **42 textured materials**; Tudor 2,922,720 B, 4 images (plaster/wood), **372 textured materials, 2 with emissiveFactor [1.0, 0.342, 0.051]**. Blender macro renders confirm visible grain/mottling on plaster and concrete (was flat solid colour) and warm glowing gable windows on the Tudor. 10 new tests (3 in `src/texture.rs` + 7 in `tests/materials.rs`).
- Note: textures are in the GLB only — the software renderer does not sample them (it does read `COLOR_0` and `emissive`). A `texture_scale=` kwarg and renderer texture sampling are follow-ups, not in v0.3.0.

### Text primitive (v0.3.0)
- `text("SAYUR", size=0.2, depth=0.02)` — a primitive (not an op): each run of "on" pixels in a built-in 5×7 bitmap font (embedded in the binary, no external font files) becomes a thin extruded box, so the text is real geometry, not a texture. `size` = glyph height (default 0.2), `depth` = extrusion thickness along Y (default 0.02); origin at baseline/left edge; reads along +X, up +Z, faces ±Y; width = `(6·n − 1) · size/7` for `n` characters. Charset: A–Z, 0–9, space, `-., / '!? ():; + =`; lowercase auto-uppercased; empty string → empty mesh; unsupported character → clean error naming it; `size`/`depth ≤ 0` → error.
- Demo: `examples/text_sign.atello` (shop sign, "SAYUR" cream on red + "TOKO" cream on green — legible straight-on in a Blender render). Shophouse GLB: 2,237,312 B, 233 meshes, `sign_A_text` + `sign_B_text` nodes present. 7 new tests in `tests/text.rs`.
- `src/text.rs`.

### Radial arrangement (v0.3.0)
- `radial(n, radius=, axis="z", start=0, face_out=true, center=(x,y,z), colors=[(r,g,b), ...])` — arranges n copies around the axis line through `center` (default the origin). Copy i sits at angle `start + i*(360/n)` degrees in the plane perpendicular to the axis, at distance `radius` from the axis, at the input mesh's axial height. Angles are right-handed per axis (z: from +X toward +Y; x: from +Y toward +Z; y: from +Z toward +X), matching `rot`.
- `radius` defaults to the input mesh's current radial distance (its bbox centre), so a mesh already placed at its ring needs only `radial(n)` — `groove | radial(12)` just works.
- `face_out=true` (default) rotates each copy about the axis by its angle offset, so it keeps its orientation relative to the radial direction (like the well's hand-placed blocks); `face_out=false` translates copies to their circle positions with the input orientation unchanged. `face_out` takes `true`/`false` or `1`/`0`.
- `colors=[c1, c2, ...]` cycles the palette per copy, like `array colors=` (stored as glTF `COLOR_0`).
- `n=1` is a single copy placed at the start angle (at the given/inferred radius).
- Demo: `examples/radial_demo.atello` (12 tiles around a tower cone, 8 posts around a well). 11 new tests in `tests/radial.rs`.
- `src/script.rs` (the `radial` pipeline op); no `mesh.rs` change — it reuses `bbox` / `translated` / `rotated` / `append` / `set_copy_colors`.
