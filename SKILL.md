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
atello check script.atello --json                 # syntax, types, dependencies, no mesh work
atello eval script.atello --out part.glb           # build + stats + export (.glb/.stl/.obj)
atello eval - --out part.glb < script.atello       # read the script from stdin
atello render script.atello --out preview.png      # software PNG preview, no GPU, no Blender
atello eval script.atello --out part.glb --lod 0.5 # scale every segs= for a cheaper export
```

### Option B — MCP server (iterative modelling, persistent scene)
```bash
atello mcp                                         # stdio JSON-RPC 2.0 server
```
Tools include `check` (analyze `code` without changing the scene), `eval` (run code, optional `out: ["part.glb"]`), `export` (`paths: [...]`), `inspect` (list parts, or `part: "name"` to drill in). The scene persists across calls.

For edits, send the complete script in each MCP call. Check
`structuredContent.diagnostics` and `graph.nodes[].dependencies` in the
`check` result. Fix errors in source order using the one-based line and
column. Use one assignment per name. Warnings about unused locals allow
evaluation. Successive `eval` calls report assignment names in
`structuredContent.incremental.evaluated` and `.reused`. Still inspect
mesh validation after eval. Rust clients can use `atello::script::check`
and retain one `atello::script::IncrementalEvaluator` per editing session.
The default retained payload budget is 64 MiB. See SPEC.md for limits.

## 2. Token-efficient workflow

1. **Batch the whole part into 1 `eval` call.** Write the complete part parametrically (scalars for shared dims, `array`/`add` for repeated elements) and pass `--out` to export in the same call.
2. **Verify from the stats, then render.** Check `V`/`F` counts, `bbox`/`size` and material names in the eval output. Then `atello render script.atello --out preview.png` and LOOK at the PNG — the software renderer (~60 ms for the lantern) shows the model upright, in correct colours (including per-instance `COLOR_0` palettes), with shadows and a metallic specular response, without Blender. Since renderer v3 it also samples procedural textures (alpha-masked leaf cards double-sided, bark/ground colour + normal maps), PCF soft shadows, ACES tonemapping and 2x2 supersampling, so previews closely match a plain glTF viewer.
3. **Keep scenes clean.** Prefix helpers with `_` (`_tmp = ...`); they stay in the scene but are excluded from exports.

## 3. Atello-Pipe — the essentials

Grammar and every operation: see `CORE_SPEC.md` (~306 tokens). Full
reference: `SPEC.md`. Notes that are not in the core spec:

- **Seeded scatter/jitter:** deterministic (same seed, byte-identical output) and prefix-stable (raising `n` does not move earlier copies). `instances=true` exports one base mesh + per-instance transforms (`EXT_mesh_gpu_instancing`, ~10x smaller GLB for forests; verified in plain Three.js against baked). `colors=` cannot combine with `instances=true` yet (clean error). Exclusion zones test copy centres only — pad the radius yourself. CSG/add/array bake instances first.
- **Leaf cards:** `card(w)` + `scatter3d(..., centers=..., instances=true)` + `mat(texture="leaf"|"sakura"|"needle"|"grass")` builds canopies without primitive blobs; alpha kinds export `alphaMode=MASK, alphaCutoff=0.45, doubleSided`, correct in plain glTF viewers. Translucency/SSS is not in the GLB — the consumer adds its own shader.
- **Foliage system (renderer-only):** grass samples the procedural ground colour at its world XY and grades base->brighter tip along each blade, with per-instance colour/alpha-edge variation and a frozen wind wave bending tips (phase across world XY); leaf/needle colour varies smoothly with world position so gradients sweep whole canopies. Preview only — not exported to GLB, consumer shader adds its own.
- **Grass cards:** `card` lies flat in the XY plane, so ground grass must stand up first: `card(0.34, 0.3) | rot(-90, 0, 0) | move(0, 0, 0.15) | scatter(..., instances=true) | mat(texture="grass")` — without the rotation it renders as a flat seaweed mat. On a round ground disc scatter with `radius=` (a bit inside the disc radius), not square `area=`, or corner cards float past the edge.
- **Booleans:** the operand may be a primitive, a part name, or a pipeline — `cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))` cuts a door opening. `cut` is deterministic (fixed in v0.3.0) — the same script evals to identical face counts every run — and per-vertex colours are preserved through all three booleans. Make cutters protrude past the target face (0.4 m cutter through a 0.3 m wall) as good practice. Inputs must be closed, watertight, outward-facing; output normals are flat/faceted.
- **Colour variation:** `array(..., colors=[c1, c2, c3])` cycles the palette per copy (stored as glTF `COLOR_0`, multiplies the material colour). Deterministic. The software renderer reads `COLOR_0`, so the palette shows in `atello render` previews as well as in the GLB.
- **Radial arrangement:** `radial(n, radius=, axis="z", start=0, face_out=true, center=(x,y,z), colors=[...])` places n copies around the axis line through `center` — copy i at angle `start + i*(360/n)`, at distance `radius` (default: the input mesh's current radial distance, so `groove | radial(12)` just works). `face_out` rotates each copy to face outward (default true); `colors=` cycles a palette per copy like `array colors=`.
- **Procedural textures.** Try `mat("clay", texture="brick", color=(1,1,1), texture_scale=1.25, seed=7)`. Use white for the original pattern colour. One repeat covers `texture_scale` metres on metre-mapped faces. Set different integer seeds per material. The five new patterns always include a packed metallic/roughness map. Legacy kinds keep the original images at seed 0 and get a packed map with nonzero seeds. See `examples/patterns/`.
- **Emissive:** `mat("name", ..., emissive=(r,g,b))` makes a material glow — exported as glTF `emissiveFactor` (linear), and shown by the software renderer. Use for windows, lamps, signs.
- **Instancing:** per-instance colour is not exported (`scatter colors=` + `instances=true` is a clean error); non-uniform scale after rotation shears lossily on export (uniform scatter scale is exact); STL/OBJ/renderer bake instances.
- **Scatter:** exclusion zones are centre-point only; impossible density/exclusion is a clean error, not a hang.
- **Text:** `text("SAYUR", size=0.2, depth=0.02)` is real extruded geometry (built-in 5×7 bitmap font, no external font files). Origin at baseline/left edge; reads along +X, up +Z. Charset A–Z, 0–9, space, `-., / '!? ():; + =`; lowercase auto-uppercased.

## 4. Limits (do not work around, report as next steps)

- **CSG:** inputs must be closed, watertight, outward-facing; output normals are flat/faceted. `cut` is deterministic and preserves per-vertex colours (`COLOR_0`) since v0.3.0. CSG tolerances scale with the mesh. Check validation after a boolean, especially for grazing cuts, very thin walls and point or edge contacts.
- **Tube:** sharp corners pinch (a single 90° corner is visibly flattened — subdivide sharp corners); tube radius must stay small vs. local curvature radius and shortest segment length; corners beyond ~120° degrade visibly.
- **Renderer:** no true transparency (alpha is MASK-tested like the GLB). Textures, alpha cards, normal maps, PCF shadows, ACES and 2x2 SSAA since renderer v3 (post-v0.3.0, local).
- **Extrude holes:** a hole touching the boundary at a single point, or in two separate places, is dropped; a hole with no visible bridge in a deeply concave outer polygon is dropped (no constructible polygon has triggered this path). Self-intersecting holes are dropped; corner doors and full-width doors work (fixed in v0.3.0).
- **Instancing:** per-instance colour is not exported (`scatter colors=` + `instances=true` is a clean error); non-uniform scale after rotation shears lossily on export (uniform scatter scale is exact); STL/OBJ/renderer bake instances.
- **Scatter:** exclusion zones are centre-point only; impossible density/exclusion is a clean error, not a hang.
- **Text:** the built-in font is 5×7 bitmap capitals only (A–Z, 0–9, space, `-., / '!? ():; + =`); no lowercase glyphs (auto-uppercased), no Unicode, no kerning.
