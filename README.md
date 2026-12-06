# Atello

**Atello** — a Rust 3D modeling engine for agents, built from scratch.
Named after Donatello, the legendary sculptor.

Atello evaluates a compact pipe language (`Atello-Pipe`) into indexed
triangle meshes and exports them as glTF 2.0 (GLB), STL or OBJ — in
milliseconds, with zero GPU required. It is designed for Muse from day
one: a token-efficient spec, a Muse `SKILL.md`, and a stdio MCP server
with `eval` / `export` / `inspect` tools. Atello is original code,
written from scratch, and stands on its own.

## Why Atello exists

Atello is built for Muse from day one: an engine whose spec, skill file,
MCP server and workflow are built around how Muse actually works
(build-check, verify renders, snapshot-push). It is a focused mesh-based
procedural engine for web props — light, fast, and token-efficient —
not a full CAD kernel.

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

Requires Rust 1.100+ (`cargo` / `rustc`).

## Usage

```bash
# Print the compact language spec
atello spec

# Build a script + export GLB (also .stl / .obj)
atello eval examples/lantern.atello --out lantern.glb

# Read a script from stdin
atello eval - --out part.glb < script.atello

# Software PNG preview (no GPU, no Blender)
atello render examples/lantern.atello --out preview.png

# Start the MCP server (stdio JSON-RPC 2.0)
atello mcp
```

## Atello-Pipe (essentials)

Z-up, metres, one statement per line, `#` comments. Full reference:
`atello spec` or [`SPEC.md`](SPEC.md).

```text
base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
posts = box(0.03, 0.03, 0.45) | move(0.24, 0, 0.285)
      | add(box(0.03, 0.03, 0.45), at=[(-0.24, 0, 0.285), (0, 0.24, 0.285), (0, -0.24, 0.285)])
```

Primitives: `box`, `cyl`, `cone`, `sphere`, `extrude2d` (with `holes=`),
`revolve`, `tube`, `arc`, `text` (extruded lettering).
Ops: `move`, `rot`, `scale`, `add`, `array` (with `colors=`), `radial`,
`mirror`, `mat` (with `texture=` / `emissive=`), `cut`, `intersect`, `union`.

## Layout

```
src/
  main.rs     CLI (spec, eval, mcp, version)
  lib.rs      library root
  mesh.rs     Mesh / Part / Material / Scene
  geom.rs     primitives, extrude (ear clipping), revolve
  script.rs   Atello-Pipe lexer, parser, evaluator
  export.rs   GLB (glTF 2.0), STL, OBJ writers (Y-up, sRGB → linear)
  mcp.rs      stdio MCP server (eval, export, inspect)
  spec.rs     the compact language spec
  csg.rs      boolean CSG: cut / intersect / union (v2; deterministic + COLOR_0 in v0.3.0)
  tube.rs     tube / arc sweep (v2)
  render.rs   software renderer, PNG previews (v2; COLOR_0 + shadows + metallic in v0.3.0)
  holes.rs    extrude with holes (v2; corner/full-width doors + self-intersection fix in v0.3.0)
  texture.rs  procedural textures: plaster / concrete / wood (v0.3.0)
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
  render.rs            software renderer (v2; COLOR_0 + shadows + metallic in v0.3.0)
  holes.rs, stress_holes.rs   extrude with holes (v2; corner/full-width doors in v0.3.0)
  v2.rs                v2 language integration (cut/tube/holes/colors/render)
  radial.rs            radial arrangement (v0.3.0)
  materials.rs         procedural textures + emissive (v0.3.0)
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
