# Atello-Pipe — Language Spec

The full reference for the Atello-Pipe language. `atello spec` prints the same text.

```
Atello-Pipe 0.3+ — compact spec (Z-up, metres, one statement per line, # comments)

STATEMENTS
  name = expr | op | op        # a part (exported unless name starts with _)
  n = 2 * 3 + 1                # scalar: numbers, + - * /, sqrt sin cos tan asin acos atan atan2 abs, pi
  centers = [(0,0,2), ...]     # list/tuple variable: bind once, reuse in any argument (centers=centers, colors=palette, at=spots)
  _tmp = ...                   # local: kept in scene, excluded from exports

PRIMITIVES (centred at origin unless placed)
  box(sx, sy, sz, at=, z0=)
  cyl(r, h, segs=32, axis="z", at=, z0=)      # axis "x" | "y" | "z"
  cone(r0, r1, h, segs=32, axis="z", at=, z0=) # r0 bottom, r1 top
  sphere(r, segs=32, at=, z0=)
  extrude2d([(x,y), ...], z0, z1, holes=[[(x,y), ...], ...])  # holes cut through (v2)
  revolve([(r,z), ...], segs=32)              # lathe profile bottom->top, r=0 auto-closes
  card(w, h=w)                 # 2-triangle UV quad for alpha leaf cards (pair with texture="leaf" etc.)
  tube(points=[(x,y,z), ...], r=, segs=32)    # sweep a circle along a polyline (v2); taper with r0=/r1= or radii=[...] per point; smooth=N Catmull-Rom spline through the points; UVs in metres
  arc(center=(x,y,z), radius=, tube_r=, a0=, a1=, segs=32)  # sweep along an arc in the XY plane, degrees (v2)
  text("...", size=0.2, depth=0.02)   # extruded lettering, built-in 5x7 font (v0.3.0)

OPERATIONS (pipeline stages after the primitive)
  move(x, y, z) | rot(rx, ry, rz)             # rot in degrees
  scale(s) | scale(sx, sy, sz)
  add(mesh, at=[(x,y,z), ...])                # merge mesh (or copies at positions)
  cut(mesh, at=) | intersect(mesh, at=) | union(mesh, at=)  # booleans (v2); mesh may be a pipeline, e.g. cut(box(1, 0.4, 2.2) | move(0, 0, 1.1))
  array(n, step=(dx,dy,dz), colors=[(r,g,b), ...])  # n copies total along step; colors= cycles a palette per copy (v2); seed=/jitter_pos=/jitter_rot=/jitter_scale=(a,b) seeded per-copy variation
  scatter(n, seed=, area=(w,d)|radius=, min_dist=, scale=(a,b), rot_y=360, tilt=0, colors=[...], instances=true, exclude=[(x,y,r),...], exclude_rect=[(x0,y0,x1,y1),...])
                               # seeded ground scatter (deterministic, prefix-stable); exclude zones are ground-plane (x,y), centre-point test; instances=true exports EXT_mesh_gpu_instancing (colors= cannot combine with instances yet)
  scatter3d(n, seed=, center=(x,y,z)|centers=[...], radii=(rx,ry,rz), shell=(lo,hi), scale=(a,b), instances=true)
                               # seeded ellipsoid-volume scatter, n per centre, full random rotation (leaf-card canopies)
  jitter(seed=, pos=, rot=, scale=(a,b))  # seeded variation of one mesh
  radial(n, radius=, axis="z", start=0, face_out=true, center=(x,y,z), colors=[(r,g,b), ...])  # n copies around the axis line through center (v0.3.0)
  mirror("x" | "y" | "z")
  mat("name", color=(r,g,b), metallic=0.0, roughness=0.8, texture="plaster"|"concrete"|"wood"|"bark"|"leaf"|"sakura"|"needle"|"grass"|"ground"|"brick"|"roof_tile"|"stone"|"metal_plate"|"fabric", texture_scale=1, seed=0, emissive=(r,g,b))

PLACEMENT
  at=(x,y,z) moves a primitive; z0=Z rests its bottom at Z.
  All colours are 0..1 floats (sRGB). Per-vertex colours (array colors=) multiply the material colour.

EXAMPLE — garden lantern (~0.83 m tall, v2: with its arc handle)
  base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
  glass = cone(0.24, 0.18, 0.45) | move(0, 0, 0.285) | mat("glass_amber", color=(0.95, 0.62, 0.15), metallic=0.0, roughness=0.3)
  glow = sphere(0.10) | move(0, 0, 0.28) | mat("glow", color=(1.0, 0.8, 0.35), metallic=0.0, roughness=0.2)
  handle = arc(center=(0, 0, 0), radius=0.24, tube_r=0.015, a0=0, a1=180, segs=24) | rot(90, 0, 0) | move(0, 0, 0.53) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)

NOTES
  - Mesh-based engine: `add` merges meshes; `cut` / `intersect` / `union` are mesh CSG (inputs must be closed, watertight, outward-facing; output normals are flat/faceted; deterministic since v0.3.0, and per-vertex colours are preserved; see src/csg.rs for limits).
  - `atello eval script.atello --out part.glb` builds + exports; `--out` also takes .stl / .obj.
  - `atello inspect script.atello [--part name] [--json]` checks solids. Read validation=VALID/INVALID on eval. Open cards are flagged. Validation is per part and allows export.
  - `atello render script.atello --out preview.png [--width 800 --height 800]` renders a software PNG preview (no GPU, no Blender) with textures, shadows, COLOR_0 and metallic/roughness maps.
  - `atello check file.atello [--json] [--lod 1]` checks the script before geometry. Use '-' for stdin.
  - Assign each name once, before use. Unused underscore locals produce warnings. Put a continuation pipe at the end of the preceding line.
  - `atello mcp` provides check, eval, export and inspect. Send the full script each time. Successful eval calls reuse unchanged assignments within this session.
  - texture_scale > 0 divides UVs (metres per tile on planar faces). seed is a u32. New patterns always use a roughness map. Legacy textures enable one with a nonzero seed.
  - Procedural textures and emissive (`emissive=(r,g,b)`) are set on `mat()` and embedded in the GLB; `text("...")` is real extruded geometry; `radial(n, ...)` arranges copies around a centre.
```

## Static analysis and caching

`atello check FILE [--json] [--lod FACTOR]` also accepts stdin via `-`.
Rust exposes `atello::script::check(src)` and `check_lod(src, lod)`.
Both return a serializable `CheckReport`. The same report appears in
`structuredContent` for the MCP tool `check` with arguments
`{"code":"w=2\np=box(w,1,1)"}`. MCP check uses LOD 1 and leaves the scene
and cache untouched. Errors set `isError` on MCP and exit status 1 on the
CLI. Warnings alone allow evaluation.

- `valid` means there are no static errors. Diagnostics include `severity`,
  `code`, `line`, `column`, `name`, `message` and an optional `suggestion`.
  Locations start at one and count Unicode scalar values, counting each tab
  once. Recovery resumes at likely statement boundaries. An unfinished
  string can consume subsequent lines. Syntax errors may cause follow-up
  diagnostics, and the graph includes only parsed assignments.
- `graph.assignments` and `graph.edges` count nodes and distinct directed
  dependencies. Each node gives its name, inferred kind, assignment location
  and direct dependencies. Local meshes still appear in the scene. Lists
  include tuples. An underscore name with no references triggers a warning.
  An unused chain does not trigger a warning for every intermediate value.
- A name must have a single definition before use. Duplicate assignments,
  forward references and cycles are errors. The old evaluator could silently
  overwrite assignments, ignore extra arguments and accept misspelled
  options. These now fail before geometry. Transform and material modifiers
  follow a pipe. Boolean arguments accept true, false or a numeric literal.
  `pi` is the predefined scalar. Strings can be used as arguments. Direct
  string assignments remain unsupported.
- The checker folds scalar expressions using the evaluator's f64 arithmetic
  and checks list shapes, named and positional arguments, finite values,
  selected ranges and supported textures. The parser bounds nesting and AST
  depth at 64 to keep recursive walks safe. Split larger expressions into
  assignments. Dependency traversal uses an explicit stack.
- To catch extreme counts before float-to-index conversion, explicit `segs`
  must be integral and at least 3. Raw and effective counts are limited to
  4,096 for the quadratic sphere grid and 65,536 for other radial primitives.
  LOD rounding and the lower clamp of 3 still apply. `smooth` allows integers
  0–65,536. Array, radial and scatter counts allow integers 1–1,000,000.
  Bevel segments remain 1–128. These per-call guards do not bound the cost
  of combinations or the total scene.
- A clean check leaves geometry-dependent checks for runtime. Examples
  include actual bevel edge membership and available width, UV overflow
  on a particular mesh, feasible scatter placement, CSG and mesh validity,
  export and rendering. Use `inspect` for closed-solid checks.

The existing `eval_script` and `eval_script_lod` entry points check the
entire script before evaluating the first assignment. They are stateless.
Use `atello::script::IncrementalEvaluator::new()` for repeated complete scripts.
`eval(src)` and `eval_lod(src, lod)` return `Result<(Scene, EvalStats), String>`.
`clear()` discards the session. The MCP server maintains one session per process.
On successful evaluation `structuredContent.incremental` contains
`evaluated` and `reused` name lists, `cached_bytes` and `byte_limit`.
Analysis and runtime failures keep the previous good revision. An export
error after successful evaluation does not roll back the scene.

Cache keys hash exact statement text from the name to the last token,
LOD bits and direct dependency hashes. Text, input names, LOD and parent hits
are verified independently to protect against collisions. Reordering independent
assignments preserves hits and changes output order to match the new source.
Whitespace inside a statement can cause a miss. A change of LOD invalidates
the entire cache. Each request still parses and checks the full script,
folds constants and copies mesh data for the caller. Counts measure assignment
execution only. Validation, exporting and rendering are separate work.

`with_byte_limit(bytes)` changes the default 64 MiB retained payload budget.
Entries are admitted in source order. An omitted parent makes its descendants
miss on the next request. Zero disables retention. The budget accounts for
entry data, identifiers, source, dependency names, list syntax, mesh arrays,
instances and material names. Shared lists are charged per binding. Hash
table spare storage, allocator overhead, the active scene and analysis data
are extra. During evaluation the old and pending revisions can coexist.
There is no cross-process, per-subexpression or multi-revision cache.

Run `cargo test --test pipe_analysis` and `cargo bench --bench pipe_check -- 9`.
The benchmark emits CSV for scalar chains and a 100-assignment session with
unchanged, leaf and root edits. The chain timings include parsing and dropping
the report. Session timings include scene construction or copying and drop.

## Closed-solid mesh validation

```sh
echo 'wall = box(4,4,2) | cut(box(2,2,4))' | atello inspect - --json
atello inspect model.atello --part wall --lod 0.5
atello eval model.atello --out model.glb
```

Rust callers can use `atello::validate::validate(&mesh)` or
`atello::validate::validate_scene(&scene)`. Both reports implement
`serde::Serialize`. The CLI and MCP keep their stats and append validation
lines. MCP also returns the scene report in `structuredContent.validation`.
CLI `inspect --json` returns that same report directly. A named inspection
includes just that part, even a local such as `_cutter`.

- The `OK [..ms]` prefix refers to successful script evaluation and its
  timing. Read `validation=INVALID` on the same line or JSON `valid` to
  check geometry. Diagnostics do not block export or set a failure exit
  code. Open surfaces such as foliage cards fail the closed-solid check
  even when they are intentional. No geometry is repaired.
- Scene validation covers exported parts independently. An empty selection
  is invalid. Totals sum each part's measurements. Overlap between distinct
  parts is neither detected nor subtracted. Use `add` to put surfaces in a
  single mesh for intersection tests. Legacy vertex and face statistics
  still include locals.
- Each issue has a kind, a full count and up to three zero-based examples.
  Text shows the first. Locations identify index offsets, original vertices,
  triangles, triangle corners, representative edge endpoints or triangle
  pairs. Bad indices, non-finite positions and degenerate faces are excluded
  from the measured triangles. Check `complete` and `checked_triangles`
  before using the numbers. Missing or invalid normals are diagnosed
  separately and still allow geometry checks.
- `watertight` requires exactly two opposite uses of every welded edge.
  Edge manifoldness tests incidence regardless of direction. Vertex
  manifoldness requires a single cyclic link. Shells are components joined
  across edges. Euler characteristic is V − E + F over referenced welded
  vertices, distinct undirected edges and retained triangles.
- Area is in m² and signed volume in m³. Only closed, consistently wound,
  manifold surfaces without detected self-intersections get
  `orientation_checked=true`. There the validator tests volume per shell,
  expecting positive exterior volumes and negative cavities by odd/even
  nesting along a +X ray. In other cases the signed tetrahedron sum
  relative to the bounding box corner is only diagnostic.
- Instances use expanded order. If the base buffers are malformed,
  a transform is invalid or expansion exceeds 1,000,000 vertices or
  triangles, the report describes the base mesh with `complete=false`
  and `valid=false`.

### Numerical scope

Let S be the largest extent of the finite referenced bounding box.
The report includes the actual tolerances. Computations use f64 on f32
input. Position welding joins to the first representative within 5e−7 S
across UV and normal splits. The twice-area threshold is 1e−12 S² before
and after welding. Triangle intersection uses 1e−10 S on the welded
surface. The near-zero shell volume threshold is 1e−15 S³. Unit normals
allow length error 1e−4. Each corner's normalized dot with the original
and welded face normals must exceed 1e−6 to accommodate smooth shading.

The median-split BVH prunes triangle pairs by bounding box. Segment
clipping includes coplanar overlap. A legitimate shared edge or corner
alone does not count as a crossing. Point and edge pinches are also
checked by topology. Dense overlapping bounds and high-valence fans can
still produce quadratic candidate counts. Run
`cargo test --release --test validate large_sphere_bvh_budget -- --nocapture`
for the 36,480-face sphere case (5 s release limit, 15 s debug).

These are floating-point checks. Close gaps, nearly coplanar faces,
ambiguous ray hits and tiny features in a large part can be misclassified.
The validator does not check UVs, colours, material maps, shading quality,
minimum wall thickness, manufacturing constraints or exported file bytes.

## Procedural patterns

```text
wall = box(3, 0.2, 2) | mat("clay", texture="brick", color=(1,1,1), texture_scale=1.25, seed=17)
wall2 = wall | move(3,0,0) | mat("clay2", seed=18)
panel = box(2, 0.1, 1) | mat("steel", texture="metal_plate", metallic=0.8, roughness=0.7)
```

| Kind | Pattern |
|---|---|
| `brick` | Staggered fired clay with recessed mortar |
| `roof_tile` | Overlapping rows with scalloped lips |
| `stone` | Irregular stones from a periodic Voronoi field |
| `metal_plate` | Brushed panels, recessed seams, screws and oxide |
| `fabric` | Two-colour herringbone weave |

- `texture_scale` defaults to 1. It must be positive and finite. The renderer, shadow pass and GLB exporter use `UV / texture_scale`. On a planar box a scale of 2 means one full tile per two metres. Cards and other meshes with normalised UVs retain their mapping. A later geometry transform can stretch the pattern. The operation leaves the original mesh UVs intact.
- `seed` (alias `texture_seed`) is an integer from 0 through 4294967295. The default is 0. Repeated `mat` calls inherit unspecified fields and override specified fields. Instances of a part share its material. Assign different seeds to separate materials for different tiles.
- Each new pattern produces three 256 × 256 images. Base colour is sRGB and multiplies the material tint. White gives the original colours. The normal map adds surface detail without displacing geometry. The linear `metallicRoughnessTexture` multiplies `roughness` by G and `metallic` by B. B is neutral except for oxidised steel. Set a nonzero `metallic` on metal parts. The software preview uses the same channels with its existing Blinn-Phong lighting.
- The nine original kinds keep their original two-image layout at seed 0. A nonzero seed enables both variation and the packed map. Alpha cards keep MASK, cutoff 0.45 and double-sided rendering.
- **Rust API.** `Material` now stores `texture_scale: f32` and `texture_seed: u32` so cloned parts, render and export agree without rewriting source UVs. For exhaustive Rust literals add these fields or use `..Default::default()`. Exhaustive matches on `TextureKind` need the five new variants. Existing image functions use seed 0. `texture::generate(kind, seed)` returns the raw maps.

Render the sample panels from `examples/patterns/` with the command at the top of each file.

Feature history: see [CHANGELOG.md](CHANGELOG.md).
