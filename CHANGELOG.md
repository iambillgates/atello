# Atello changelog

Feature history moved out of SPEC.md so the reference stays lean.

## v2 features in detail

### Boolean cut / intersect / union (`src/csg.rs`)
- `wall = box(4, 0.3, 3) | move(0, 0, 1.5) | cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))` — cuts a real door opening through the wall.
- The operand may be a primitive, a part name, or a full pipeline (`box(...) | move(...) | rot(...)`). An optional `at=(x,y,z)` (or a list) translates the cutter before the operation.
- Supply closed, consistently outward-wound triangle solids. Small axis-aligned models use a common grid. Other models subdivide the actual triangle intersection segments. For coincident patches the first operand owns the surface when a boundary is required. Split vertices carry interpolated colours. The rebuilt mesh has faceted normals from the final stored positions.
- Working coordinates use f64 with the longest joint bounding-box extent scaled to one. Plane comparisons use 1e−11 in that frame. The geometric weld radius is 5e−7 of each input or output extent, as in the validator. Rebuilding after f32 rounding cancels oppositely wound duplicate sheets. A face below the validator's twice-area threshold of 1e−12 S² can trigger an edge contraction up to 2e−6 S, where S is the output extent. It must preserve the local link and the orientation of surviving incident faces. This changes geometry near the resolution limit.
- Very small gaps, nearly coplanar crossings, extreme feature-size ratios and large world offsets can still lose precision. Contact at only a vertex or edge can yield a non-manifold boundary. Inspect the result before using it as a new operand. The API still returns a mesh, including for singular results.
- Complexity depends on local intersections. Bounding boxes prune pairs, but many overlapping bounds and centroid classification can still cost quadratic time. A face with k cut points may require cubic work to complete the planar graph. The fuzz harness has explicit budgets. Arbitrary production inputs do not have a hard execution limit.
- Demo: `examples/bool_opening.atello` (wall with door + window, volume 2.58).

#### Replaying CSG tests

```sh
cargo test --locked --test csg_regression --test csg_contacts --test csg_fuzz
ATELLO_CSG_CASES=3600 ATELLO_CSG_PRLIMIT=1 cargo test --release --locked --test csg_fuzz -- --nocapture --test-threads=2
ATELLO_CSG_START=1310 ATELLO_CSG_CASES=1 cargo test --release --test csg_fuzz seeded_solid_pairs -- --exact --nocapture
cargo test --test csg_contacts -- --ignored --nocapture
```

The last command deliberately runs the five known singular solid checks and
currently fails. The ordinary contact tests require the validator to diagnose
those same singularities. See `tests/csg_contacts.rs` for the complete inputs.

The two proptest streams use seed `0x4154454c4c4f2026` and independent
case IDs. They run 72 pairs each by default. The generator cycles through
36 primitive pairings before placing the larger volume first for difference.
It varies rotation, nonuniform dimensions, translation and a common unit
factor from 1e−8 to 1e8. In the first stream, solids either contain zero or
have disjoint bounding balls. In the offset stream, interior points near two
vertices coincide. These witnesses make expected emptiness independent of
the CSG output. Containment in both orders, thin walls, tangencies, split
components, genus and chained cuts also have directed fixtures.

Each random pair runs in its own process with a 5 s deadline, up to 256
triangles per operand and 16,384 triangles per result. Linux checks sampled
resident memory against 256 MiB. Set `ATELLO_CSG_PRLIMIT=1` on Linux with
`prlimit` installed to cap each worker's address space at 512 MiB.

Every nonempty random result must pass the unchanged mesh validator. Empty
results must have all buffers empty. In addition to volume bounds, the
oracle checks D + I = A and U + I = A + B for signed volumes of difference,
intersection, union and inputs. Relative error is bounded by 64 times f32
epsilon (about 7.63e−6), applied to A and A + B respectively. For these
well-scaled solids the seam radius alone is about four f32 epsilons per
dimension. The budget allows for three dimensions and independently rounded
surfaces in both terms. This is an empirical bound, with no absolute floor
and no change to validator tolerances.

### Tube / arc sweep (`src/tube.rs`)
- `tube(points=[(x,y,z), ...], r=, segs=)` — sweep a circle along a polyline. `arc(center=, radius=, tube_r=, a0=, a1=, segs=)` — sweep along a circular arc in the XY plane (angles in degrees); rotate into place with `rot`.
- Method: parallel-transport (rotation-minimising) frames, so the tube never twists around its centreline; closed loops distribute the holonomy residual evenly so the seam closes with no twist step.
- Limits: sharp corners pinch (a single 90° corner is visibly flattened, 0.707 area factor at the joint — subdivide sharp corners); tube radius must stay small vs. local curvature radius and shortest segment length, or neighbouring rings intersect; corners beyond ~120° degrade visibly.
- Demo: `examples/tube_handle.atello` (lantern + arc handle, barrel + stave groove).

### Software renderer (`src/render.rs`)
- `atello render script.atello --out preview.png [--width 800 --height 800]` — renders a PNG preview without Blender or a GPU. Isometric camera, Lambert shading, warm key + cool fill, light-cream background, sRGB-correct colours.
- The lantern renders in ~60 ms at 800×800; the settlement house (~15k faces) in ~80 ms.
- Limits: no true transparency (alpha MASK only). Renderer v3 (post-v0.3.0, local) samples procedural textures + normal maps, renders alpha cards double-sided, PCF soft shadows, ACES tonemapping, hemisphere AO approximation, foliage wrap/translucency, and 2x2 supersampling. (Fixed in v0.3.0: the renderer now reads per-vertex colours (`COLOR_0`), renders shadows from a 512×512 shadow map, and shades metallic parts with a Blinn-Phong specular highlight. See "Renderer: COLOR_0, shadows, metallic (v0.3.0)" below.)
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
- In the original seed-zero materials, each used kind contributes two textures sharing one sampler (repeat wrap); the material JSON gets `baseColorTexture` + `normalTexture`; `images`/`textures`/`samplers` are omitted when no textures are used.
- Proof: cottage GLB 1,718,820 B, 4 images (plaster/wood colour+normal), **193 materials with baseColorTexture+normalTexture**; shophouse 2,108,372 B, 4 images (concrete/wood), **42 textured materials**; Tudor 2,922,720 B, 4 images (plaster/wood), **372 textured materials, 2 with emissiveFactor [1.0, 0.342, 0.051]**. Blender macro renders confirm visible grain/mottling on plaster and concrete (was flat solid colour) and warm glowing gable windows on the Tudor. 10 new tests (3 in `src/texture.rs` + 7 in `tests/materials.rs`).
- Note: renderer v3 samples the same textures (bilinear repeat, alphaCutoff 0.45, double-sided alpha kinds, tangent-space normal perturbation; alpha kinds skip normal perturbation). See "Procedural patterns" above for scale, seed and packed maps.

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

## Post-v0.3.0 updates in detail (unreleased, local)

### Seeded scatter / jitter / instancing
- `scatter(n, seed=, area=(w,d)|radius=, min_dist=, scale=(a,b), rot_y=360, tilt=0, colors=[...], instances=true, exclude=[(x,y,r),...], exclude_rect=[(x0,y0,x1,y1),...])` — ground-plane scatter. RNG is a SplitMix64 hash of (seed, attempt, salt): deterministic, order-independent and prefix-stable (raising `n` does not move earlier copies; same seed, byte-identical GLB). Impossible density/exclusion is a clean error.
- `exclude`/`exclude_rect` are ground-plane (x,y) zones (Atello is Z-up); the test is centre-point only, so pad radii for large copies. Placement without zones is unchanged.
- `scatter3d(n, seed=, center=|centers=[...], radii=(rx,ry,rz), shell=(lo,hi), scale=(a,b), instances=true)` — ellipsoid-volume scatter, `n` per centre, full random rotation; `centers=` puts hundreds of canopy clusters into one instanced part per layer.
- `jitter(seed=, pos=, rot=, scale=(a,b))` and `array(..., seed=, jitter_pos=, jitter_rot=, jitter_scale=(a,b))` — seeded per-copy variation.
- `instances=true` exports `EXT_mesh_gpu_instancing` (one base mesh + TRS accessors). Verified in plain Three.js against the baked export (identical drawn tris/bbox); a 40-tree forest GLB drops ~10x. Limits: `colors=` cannot combine with `instances=true` yet (clean error, per-instance colour unexported); CSG/`add`/`array`/`radial`/`mirror` bake instances first; non-uniform scale after rotation shears lossily; STL/OBJ/renderer bake.

### Tapered / spline tube, card, alpha textures
- `tube(..., r0=, r1=)` or `radii=[...]` per point tapers the sweep; `smooth=N` runs a Catmull-Rom spline through the control points (radii interpolated) — no kinked two-cylinder trunks. Tube UVs are in metres (texture tiles per metre; this changes existing tube texture scale, intended).
- `card(w, h=w)` is a 2-triangle UV 0..1 quad for leaf cards.
- New procedural texture kinds `bark`, `ground` and alpha-masked `leaf`, `sakura`, `needle`, `grass`. Alpha kinds export glTF `alphaMode=MASK`, `alphaCutoff=0.45`, `doubleSided=true` plus base-colour + normal textures, and render correctly in plain glTF viewers (verified, no black squares). Translucency/SSS is not in the GLB.

### List variables, LOD, exporter size
- `centers = [(0,0,2), ...]` binds a list/tuple once; the name substitutes in any argument position (`centers=centers`, `colors=palette`, `at=spots`, tube `points=pts`). Aliasing works (`again = centers`).
- `atello eval/render --lod 0.5` scales every `segs=` (including the default 32), clamped at 3.
- GLB exporter: uint16 indices when vertex count allows; identical texture images deduped by content (the generic alpha normal map embeds once, not per kind).
