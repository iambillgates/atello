//! The Atello-Pipe language spec (printed by `atello spec`).
//! Kept compact on purpose: this is the whole reference a Muse agent
//! needs to write Atello scripts.

pub const SPEC: &str = r#"Atello-Pipe 0.3+ — compact spec (Z-up, metres, one statement per line, # comments)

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
  bevel(edges=[(0,1), ...], width=, segments=1)  # zero-based position pairs or edges="all", 1 chamfer, 2..128 round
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
"#;
