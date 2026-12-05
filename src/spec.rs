//! The Atello-Pipe language spec (printed by `atello spec`).
//! Kept compact on purpose: this is the whole reference a Muse agent
//! needs to write Atello scripts.

pub const SPEC: &str = r#"Atello-Pipe 0.1 — compact spec (Z-up, metres, one statement per line, # comments)

STATEMENTS
  name = expr | op | op        # a part (exported unless name starts with _)
  n = 2 * 3 + 1                # scalar: numbers, + - * /, sqrt sin cos tan asin acos atan atan2 abs, pi
  _tmp = ...                   # local: kept in scene, excluded from exports

PRIMITIVES (centred at origin unless placed)
  box(sx, sy, sz, at=, z0=)
  cyl(r, h, segs=32, axis="z", at=, z0=)      # axis "x" | "y" | "z"
  cone(r0, r1, h, segs=32, axis="z", at=, z0=) # r0 bottom, r1 top
  sphere(r, segs=32, at=, z0=)
  extrude2d([(x,y), ...], z0, z1)             # closed 2D polygon, no holes in v1
  revolve([(r,z), ...], segs=32)              # lathe profile bottom->top, r=0 auto-closes

OPERATIONS (pipeline stages after the primitive)
  move(x, y, z) | rot(rx, ry, rz)             # rot in degrees
  scale(s) | scale(sx, sy, sz)
  add(mesh, at=[(x,y,z), ...])                # merge mesh (or copies at positions)
  array(n, step=(dx,dy,dz))                   # n copies total along step
  mirror("x" | "y" | "z")
  mat("name", color=(r,g,b), metallic=0.0, roughness=0.8)

PLACEMENT
  at=(x,y,z) moves a primitive; z0=Z rests its bottom at Z.
  All colours are 0..1 floats.

EXAMPLE — garden lantern (~0.83 m tall)
  base = cyl(0.28, 0.06) | move(0, 0, 0.03) | mat("dark_metal", color=(0.12, 0.12, 0.14), metallic=0.8, roughness=0.4)
  glass = cone(0.24, 0.18, 0.45) | move(0, 0, 0.285) | mat("glass_amber", color=(0.95, 0.62, 0.15), metallic=0.0, roughness=0.3)
  glow = sphere(0.10) | move(0, 0, 0.28) | mat("glow", color=(1.0, 0.8, 0.35), metallic=0.0, roughness=0.2)

NOTES (v1)
  - Mesh-based engine: `add` merges meshes; there is NO boolean cut/intersect yet (v2).
  - `atello eval script.atello --out part.glb` builds + exports; `--out` also takes .stl / .obj.
  - `atello mcp` starts the stdio MCP server (tools: eval, export, inspect).
"#;
