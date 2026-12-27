//! Atello — a Muse-native procedural 3D engine in Rust (from scratch).
//!
//! Mesh-based (no B-rep CAD kernel): primitives, extrude, revolve and
//! transforms produce indexed triangle meshes, which are combined by
//! concatenation and exported as glTF 2.0 (GLB), STL or OBJ.

pub mod bevel;
pub mod csg;
pub mod export;
pub mod geom;
pub mod holes;
pub mod mcp;
pub mod mesh;
pub mod render;
pub mod rng;
pub mod script;
pub mod spec;
mod surface;
pub mod text;
pub mod texture;
pub mod tube;
pub mod validate;

pub use mesh::{Material, Mesh, Part, Scene};
pub use script::{eval_script, eval_script_lod};
pub use spec::SPEC;
