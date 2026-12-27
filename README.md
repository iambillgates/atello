# Atello

**Atello** — a Rust 3D modeling engine for agents, built from scratch.
Named after Donatello, the legendary sculptor.

Atello evaluates a compact pipe language (`Atello-Pipe`) into indexed
triangle meshes and exports them as glTF 2.0 (GLB), STL or OBJ — in
milliseconds, with zero GPU required. It is designed for Muse from day
one: a token-efficient spec, a Muse `SKILL.md`, and a stdio MCP server
with `check` / `eval` / `export` / `inspect` tools. Atello is original code,
written from scratch, and stands on its own.

## Why Atello exists

Atello is built for Muse from day one: an engine whose spec, skill file,
MCP server and workflow are built around how Muse actually works
(build-check, verify renders, snapshot-push). It is a focused mesh-based
procedural engine for web props — light, fast, and token-efficient —
not a full CAD kernel.

## What's new in v0.4.0

- **Bevel** — `bevel(edges="all", width=, segments=)` chamfers or rounds
  selected feature edges (segments 1 = chamfer, 2–128 = rounded arc).
- **Pattern materials** — seamless procedural `brick`, `roof_tile`,
  `stone`, `metal_plate` and `fabric`, with `texture_scale=`, deterministic
  `seed=`, and metallic-roughness maps exported to GLB.
- **Mesh validator** — `eval` and `inspect` report `validation=VALID/INVALID`
  per part: watertightness, manifold edges/vertices, degenerate triangles,
  normals, Euler characteristic, volume, and self-intersections.
- **CSG hardening** — cut/union/intersect fuzzed over 21,600 operations;
  coplanar, flush-face, identical-operand and extreme-scale cases fixed at
  the root. Five singular-contact cases remain documented limits.
- **Faster renderer** — screen-space binning, deferred shading and
  deterministic threads; 4.2–9.5x faster on heavy scenes, PNG output
  byte-identical across thread counts.
- **Static analysis** — `atello check` catches undefined/duplicate names,
  unknown operations and arguments, type mismatches and cycles before any
  geometry runs, with line:column diagnostics and did-you-mean suggestions.
  MCP `eval` reuses unchanged assignments within a session.
- **Scatter and instancing** — seeded `scatter`/`scatter3d`/`jitter`,
  alpha-card foliage, glTF `EXT_mesh_gpu_instancing`, list variables, LOD.

Breaking change: duplicate assignments and unknown arguments, previously
ignored, are now errors reported by `check`.

## Measured data

Numbers below were measured on local binaries (December 2026; Atello
figures re-verified 27 December 2026 against the v0.4.0 candidate), not
estimated from documentation, except where marked. Tokens are approximated
as characters / 4.

### Token cost for agents

| Cost | Atello v0.4.0 | Forma 0.4.4 | Blender 5.3 + third-party MCP |
|---|---|---|---|
| Built-in MCP | Yes, `atello mcp` | Yes, `forma-mcp` | No |
| MCP tools | 4 (check, eval, export, inspect) | 4 | 4–92 by profile |
| `tools/list` schema | 1,117 chars ≈ **279 tokens** | 2,594 chars ≈ 648 tokens | ~500–2,000 tokens (estimate) |
| Core spec an agent reads first | **≈306 tokens** | ≈300 tokens | varies |
| Full reference docs | ≈6,622 tokens, on demand | AGENTS.md + llms.txt ≈5,264 tokens (current repo) | varies |
| One complex asset (560-part Tudor) | ~74,000 tokens one-shot; ~51,500 two-stage; ~38,000–43,000 with component library | ~75,000 (same-pattern estimate) | ~50,000–90,000+ (estimate) |
| Binary / install size | 2.7 MB | 2.9 MB | ~1.3 GB |

Estimate rows are models, not measurements: the Tudor total combines the
measured script (~25,755 tokens) and eval report (~11,517 tokens) with
reasoning and iteration allowances from December 2026 sessions. Forma and
Blender totals use the same pattern. Everything else in the table was
measured directly.

The core spec stays small on purpose: an agent starts from ~306 tokens,
`check` catches language errors before geometry runs, and the full
reference is read only when needed. The core spec is
[`CORE_SPEC.md`](CORE_SPEC.md).

### Verification data

| Check | Result |
|---|---|
| Release test suite | **213 passed, 0 failed**, 5 ignored (documented CSG singular contacts) |
| Bevel property tests | 8,190 successful bevels: every non-empty edge selection of a box, 2 segment counts |
| CSG fuzz campaign | 7,200 operand pairs / 21,600 operations, all random pairs passed the validator oracle |
| Renderer exactness | 396/396 PNG comparisons byte-identical across 12 scenes and thread counts 1–32 |
| Renderer speed (release, 8 threads, AMD EPYC) | foliage 8,192 instances 1,595 → 168 ms (9.5x); house 507 → 122 ms (4.2x) |
| Static check speed (release) | 1,000 assignments in ~1 ms; 10,000 in ~16 ms |
| Validator scale | 36,480-face sphere: ~306k candidate pairs checked of 665M, 68 ms |
| Validation report cost | Compact by default: detail lines only for INVALID parts plus one total line; full per-part data in `inspect --json` |

### Capability comparison

| Capability | Atello v0.4.0 | Forma 0.4.4 | Blender 5.3 |
|---|---|---|---|
| Bevel | Yes | Yes | Yes |
| Boolean CSG | Mesh CSG, fuzz-tested | B-rep CAD kernel | Mesh modifier |
| Mesh validation report | **Yes, per part** | Lint + contact graph | No built-in lint |
| Static script check (before geometry) | **Yes, `check`** | No; `lint` evaluates the script first | No; Python syntax compile only |
| Procedural pattern materials | **Yes, 14 textures** | No | Node shaders |
| STEP / 3MF export | No | **Yes** | Add-on |
| Sculpt / animation / simulation | No | No | **Yes** |
| License | MIT | GPL-3.0 | GPL |

Atello is the light agent-native engine; Forma leads on CAD precision and
manufacturing formats; Blender remains the full artist suite and final
render/sculpt complement.

### Procedural materials

Fourteen seamless procedural textures, deterministic by seed, with
roughness/metallic maps exported to GLB. Panels rendered by Atello itself:

| brick | roof_tile | stone | metal_plate | fabric |
|---|---|---|---|---|
| <img src="gallery/materials/brick.png" width="160" alt="Brick" /> | <img src="gallery/materials/roof_tile.png" width="160" alt="Roof tile" /> | <img src="gallery/materials/stone.png" width="160" alt="Stone" /> | <img src="gallery/materials/metal_plate.png" width="160" alt="Metal plate" /> | <img src="gallery/materials/fabric.png" width="160" alt="Fabric" /> |

| plaster | concrete | wood | bark | ground |
|---|---|---|---|---|
| <img src="gallery/materials/plaster.png" width="160" alt="Plaster" /> | <img src="gallery/materials/concrete.png" width="160" alt="Concrete" /> | <img src="gallery/materials/wood.png" width="160" alt="Wood" /> | <img src="gallery/materials/bark.png" width="160" alt="Bark" /> | <img src="gallery/materials/ground.png" width="160" alt="Ground" /> |

Plus alpha cards: leaf, sakura, needle, grass.

## Gallery — what Atello has generated

Every model below is built by an Atello-Pipe script in `examples/`,
exported as a valid glTF 2.0 GLB, and rendered (Blender Cycles).
Reproduce any of them with:

```bash
atello eval examples/<name>.atello --out <name>.glb
```

### Hero: the medieval tower house

`examples/tower_house.atello` — a storybook medieval half-timbered
house with a tall octagonal stone tower, timber gallery with X-bracing,
steep conical shingled roof + spire, red ground floor, half-timbered
upper floor, lean-to, balcony, red flag, arched windows/door, fence,
chimney (79 distinct components).

- **168 parts, 39,717 verts, 16,536 faces.**

![Medieval tower house](gallery/tower-house.jpg)

### The European settlement — 8 assets

A complete set of European settlement props, each built brick-by-brick
and tile-by-tile (no boolean cut in v1 — door/window openings are made
by omitting bricks). Individual bricks, terracotta roof tiles, stone
blocks, wood planks with gaps and grooves throughout.

| Model | Render | Parts | Verts | Faces | What it is |
|---|---|---|---|---|---|
| `house` | <img src="gallery/house.jpg" width="160" alt="House" /> | 33 | 39,817 | 15,156 | Brick cottage, 309 bricks, 226 roof tiles, door + 4 windows, chimney |
| `well` | <img src="gallery/well.jpg" width="160" alt="Well" /> | 21 | 11,090 | 10,176 | Stone well, 36 blocks, 36 roof tiles, domed water, crank + bucket |
| `fountain` | <img src="gallery/fountain.jpg" width="160" alt="Fountain" /> | 15 | 8,527 | 14,176 | Two-tier fountain, domed water + ripple rings in both basins |
| `lamp_post` | <img src="gallery/lamp-post.jpg" width="160" alt="Lamp post" /> | 11 | 6,139 | 7,868 | Lamp post, amber glass + glow, frame ribs, cone cap |
| `market_stall` | <img src="gallery/market-stall.jpg" width="160" alt="Market stall" /> | 18 | 15,643 | 21,432 | Market stall, 46 roof tiles, plank counter, fruit, crates |
| `bench` | <img src="gallery/bench.jpg" width="160" alt="Bench" /> | 11 | 1,168 | 472 | Bench, slatted seat + back, armrests, bolts |
| `barrel` | <img src="gallery/barrel.jpg" width="160" alt="Barrel" /> | 3 | 2,477 | 3,904 | Barrel, revolved bulge, 3 bands (stave grooves: see v2 `tube_handle.atello`, 12 grooves via v0.3.0 `radial`) |
| `signpost` | <img src="gallery/signpost.jpg" width="160" alt="Signpost" /> | 11 | 3,314 | 4,020 | Signpost, 3 arrow boards, grooves, wrap bands |

### The garden lantern

`examples/lantern.atello` — the smoke-test garden lantern (7 parts,
2,298 verts, 2,480 faces, 0.79 m tall). The arc handle is in v2:
`examples/tube_handle.atello` — the lantern with its arc handle
(12 parts) plus a barrel with a stave groove.

![Garden lantern](gallery/lantern.jpg)

### v2 demos

| Demo | What it proves |
|---|---|
| `examples/bool_opening.atello` | Boolean cut — a wall with a real door + window opening (volume 2.58, 120 faces) |
| `examples/tube_handle.atello` | Tube/arc sweep — lantern arc handle + barrel stave groove (now 12 grooves via v0.3.0 `radial`) |
| `examples/extrude_holes.atello` | Extrude holes — a wall with a door + two windows (volume 1.76) |
| `examples/array_colors.atello` | Per-instance colours — 6 bricks in 3 shades, 9 tiles in 2 shades (glTF `COLOR_0`) |

## Build

```bash
cargo build --release
./target/release/atello spec
```

Requires a Rust toolchain (`cargo` / `rustc`, edition 2021). Developed and
tested with Rust 1.100.1; no minimum version is pinned in `Cargo.toml`
(`rust-version` is unset), so older toolchains are untested, not
known-broken.

## Usage

```bash
# Print the compact language spec
atello spec

# Build a script + export GLB (also .stl / .obj)
atello eval examples/lantern.atello --out lantern.glb

# Read a script from stdin
atello eval - --out part.glb < script.atello

# Inspect a closed solid and get structured diagnostics
echo 'base = box(2,2,2)' | atello inspect - --part base --json

# Software PNG preview (no GPU, no Blender)
atello render examples/lantern.atello --out preview.png

# Cheaper export: scale every segs= count
atello eval examples/lantern.atello --out lantern.glb --lod 0.5

# Start the MCP server (stdio JSON-RPC 2.0)
atello mcp
```

`eval` and MCP `inspect` report closed-solid validity per exported part.
`OK` describes script execution. Check the accompanying `validation` field
for mesh status. Open cards are flagged and remain exportable. See
[validation semantics and limits](SPEC.md#closed-solid-mesh-validation)
for the Rust API, tolerances and issue examples.

## Check and edit a script

```sh
atello check model.atello
echo 'x = sphere(1, segs=2)' | atello check - --json
```

`check` reports errors, warnings and dependencies before any geometry runs.
It exits with 1 for errors and 0 for a clean check or warnings alone.
Each assignment needs a unique name. For example, write
`_base = box(1,1,1)` then `part = _base | scale(2)`.

```rust
use atello::script::{check, IncrementalEvaluator};

let src = "w=2\npart=box(w,1,1)\nfixed=card()";
assert!(check(src).valid);
let mut session = IncrementalEvaluator::new();
session.eval(src).unwrap();
let (scene, stats) = session.eval(&src.replace("w=2", "w=3")).unwrap();
assert_eq!(stats.evaluated, ["w", "part"]);
assert_eq!(stats.reused, ["fixed"]);
assert_eq!(scene.parts.len(), 2);
```

MCP `check` accepts `{"code":"..."}`. MCP `eval` keeps the last successful
revision in memory and includes `structuredContent.incremental`. The CLI
and `eval_script` are single-shot. See [static analysis and caching](SPEC.md#static-analysis-and-caching)
for diagnostics, numeric limits, cache costs and benchmark instructions.

## Atello-Pipe (essentials)

Z-up, metres, one statement per line, `#` comments. Full reference:
`atello spec` or [`SPEC.md`](SPEC.md).

```text
base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
posts = box(0.03, 0.03, 0.45) | move(0.24, 0, 0.285) |
        add(box(0.03, 0.03, 0.45), at=[(-0.24, 0, 0.285), (0, 0.24, 0.285), (0, -0.24, 0.285)])
```

Primitives: `box`, `card` (alpha leaf-card quad), `cyl`, `cone`, `sphere`,
`extrude2d` (with `holes=`), `revolve`, `tube` (tapered `r0=`/`r1=`/
`radii=[...]`, `smooth=N` spline), `arc`, `text` (extruded lettering).
Ops: `move`, `rot`, `scale`, `add`, `array` (with `colors=` and seeded
jitter), `radial`, `scatter` / `scatter3d` / `jitter` (seeded,
deterministic; `instances=true` exports glTF `EXT_mesh_gpu_instancing`),
`mirror`, `bevel`, `mat` (with `texture=` / `texture_scale=` / `seed=` /
`emissive=`), `cut`, `intersect`, `union`.
List/tuple variables (`centers = [(0,0,2), ...]`) bind once and reuse in
any argument. `atello eval/render --lod 0.5` scales segment counts.

## Procedural material samples

```bash
cargo run --release -- render examples/patterns/brick.atello --width 1280 --height 1280 -o brick.png
```

The examples also cover `roof_tile`, `stone`, `metal_plate` and `fabric`.
Use `mat("clay", texture="brick", texture_scale=1.25, seed=17)` for a
repeat every 1.25 metres on planar faces. See [SPEC.md](SPEC.md#procedural-patterns)
for UV conventions, seed compatibility and the Rust material fields.

## Layout

```
src/
  main.rs     CLI (spec, eval, mcp, version)
  lib.rs      library root
  mesh.rs     Mesh / Part / Material / Scene
  geom.rs     primitives, extrude (ear clipping), revolve
  script/     Atello-Pipe parser, static analysis, incremental cache
  bevel/      feature-edge bevel / chamfer
  validate/   closed-solid mesh validator
  surface.rs  shared surface intersection helpers
  export.rs   GLB (glTF 2.0), STL, OBJ writers (Y-up, sRGB → linear)
  mcp.rs      stdio MCP server (check, eval, export, inspect)
  spec.rs     the compact language spec
  csg.rs      boolean CSG: cut / intersect / union (v2; deterministic + COLOR_0 in v0.3.0)
  tube.rs     tube / arc sweep (v2)
  render.rs   software renderer, PNG previews (v3; textures + alpha cards + PCF shadows + ACES + SSAA)
  holes.rs    extrude with holes (v2; corner/full-width doors + self-intersection fix in v0.3.0)
  texture.rs  procedural textures: plaster / concrete / wood / bark /
              ground + alpha cards leaf / sakura / needle / grass
  texture/pattern.rs   tileable colour, height and metallic/roughness fields
  rng.rs      seeded hash RNG for scatter / jitter (deterministic)
  text.rs     text primitive, built-in 5×7 bitmap font (v0.3.0)
examples/
  lantern.atello       garden lantern (7 parts, ~0.79 m)
  house.atello         European brick cottage (33 parts)
  well.atello          stone well (21 parts)
  fountain.atello      two-tier fountain (15 parts)
  lamp_post.atello     lamp post (11 parts)
  market_stall.atello  market stall (18 parts)
  bench.atello         bench (11 parts)
  barrel.atello        barrel (3 parts)
  signpost.atello      signpost (11 parts)
  tower_house.atello   medieval tower house (168 parts)
  gen_house.py, gen_tower_house.py, gen_well.py
                       generators that emit the brick/tile position lists
  bool_opening.atello  wall with door + window openings (v2 CSG demo)
  tube_handle.atello   lantern + arc handle, barrel + 12 stave grooves via radial (v2 + v0.3.0)
  extrude_holes.atello wall with door + two windows (v2 holes demo)
  array_colors.atello  6 bricks / 3 shades, 9 tiles / 2 shades (v2)
tests/
  smoke.rs             lantern GLB round-trip + extrude/revolve/array
  csg.rs               boolean CSG (v2; determinism + COLOR_0 in v0.3.0)
  tube.rs              tube / arc sweep (v2)
  render.rs            software renderer (v3; textures + alpha cards + PCF shadows + ACES + SSAA)
  holes.rs, stress_holes.rs   extrude with holes (v2; corner/full-width doors in v0.3.0)
  v2.rs                v2 language integration (cut/tube/holes/colors/render)
  radial.rs            radial arrangement (v0.3.0)
  materials.rs         procedural textures + emissive (v0.3.0)
  deep_experiment.rs, round3_experiment.rs
                       seeded scatter/jitter, tapered tube, instancing,
                       LOD, exclusion zones, alpha cards
  list_vars_export.rs  list variables, uint16 indices, image dedupe
  text.rs              text primitive (v0.3.0)
SKILL.md               the Muse skill file
SPEC.md                the full language spec
```

## Status

**v1 — complete.** Mesh core, primitives, transforms, extrude, revolve,
array, GLB / STL / OBJ export (GLB verified by round-tripping through
the `gltf` crate), CLI (`spec`, `eval`, `mcp`, `version`), MCP server
(`eval`, `export`, `inspect`), `SKILL.md` + `SPEC.md`, and the 10
generated models above (lantern + 8 settlement assets + tower house).
Export is Y-up correct and converts sRGB → linear, so GLBs import
upright with rich colours in Blender / Three.js.

**v2 — complete.** Boolean cut / intersect / union (mesh CSG), tube /
arc sweep, software renderer for `.png` previews (`atello render`),
extrude holes, EPIPE fix, per-instance colour variation (`array
colors=`, glTF `COLOR_0`), and a sphere pole fix found by the renderer.
All six v2 features are wired into the Atello-Pipe language, tested
(37 tests green), and documented in `SPEC.md`.

**v0.4.0.** Bevel, pattern materials, mesh validator, CSG fuzz hardening,
renderer optimization, DSL static analysis with `check`, plus the
post-v0.3.0 work below. 213 release tests green.

**Post-v0.3.0 work included in v0.4.0.** Seeded `scatter`/`scatter3d`/`jitter`
(deterministic, prefix-stable, ground exclusion zones), glTF
`EXT_mesh_gpu_instancing` export (verified in a plain Three.js viewer
against the baked export), tapered/spline `tube` with metre UVs, `card`
primitive + alpha-masked procedural textures (`leaf`/`sakura`/`needle`/
`grass`, plus `bark`/`ground`), list/tuple variables, `--lod`, and
exporter size wins (uint16 indices, identical-image dedupe). Honest
limits: per-instance colour is not exported with instancing yet,
exclusion zones test copy centres only, alpha-card translucency is the
consumer's shader work (glTF has no SSS). The software renderer is
now v3: it samples textures (alpha MASK cards double-sided, normal
maps), PCF soft shadows, ACES tonemapping, hemisphere AO
approximation, and 2x2 supersampling.

**v0.3.0 — complete.** The v2 follow-up: CSG `cut` is now deterministic
and preserves per-vertex colours (the v2 non-determinism is fixed);
the software renderer reads `COLOR_0` and renders shadows + metallic
response; `extrude2d holes=` is verified (corner/full-width doors work,
self-intersecting holes are dropped); procedural textures
(`plaster` / `concrete` / `wood`, embedded in the GLB) and emissive
materials (`mat(..., emissive=...)`); a `text("...")` primitive with a
built-in 5×7 font (real extruded geometry); and a `radial(n, ...)` op
for copies arranged around a centre. 95 tests green.

## License

MIT. Atello is original work by Allen Hue.
