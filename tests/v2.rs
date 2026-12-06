//! v2 language integration tests: the features wired into Atello-Pipe
//! (cut/intersect/union, tube/arc, extrude2d holes, array colors,
//! render) must work end-to-end from scripts, not just at the Rust level.

use atello::export::write_glb;
use atello::render::render_png;
use atello::script::eval_script;
use std::path::PathBuf;

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}

fn mesh_volume(mesh: &atello::Mesh) -> f64 {
    let mut vol = 0.0f64;
    for tri in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        );
        let cr = [
            (b[1] as f64 * c[2] as f64 - b[2] as f64 * c[1] as f64),
            (b[2] as f64 * c[0] as f64 - b[0] as f64 * c[2] as f64),
            (b[0] as f64 * c[1] as f64 - b[1] as f64 * c[0] as f64),
        ];
        vol += (a[0] as f64 * cr[0] + a[1] as f64 * cr[1] + a[2] as f64 * cr[2]) / 6.0;
    }
    vol
}

#[test]
fn cut_via_script_cuts_a_real_doorway() {
    let src = std::fs::read_to_string(examples().join("bool_opening.atello"))
        .expect("bool_opening.atello must exist");
    let scene = eval_script(&src).expect("bool_opening must evaluate");
    let wall = scene.get("wall").expect("wall part must exist");
    // 4x0.3x3 wall minus door (1x0.4x2.2) minus window (1.2x0.4x1.0):
    // 3.6 - 0.66 - 0.36 = 2.58.
    let vol = mesh_volume(&wall.mesh);
    assert!(
        (vol - 2.58).abs() < 0.01,
        "cut wall volume should be 2.58, got {vol:.4}"
    );
    assert_eq!(wall.mesh.face_count(), 120, "cut wall should have 120 faces");
    assert_eq!(scene.exported().len(), 5);
}

#[test]
fn intersect_and_union_via_script() {
    // Offset (1, 0.5, 0.3) so no faces are coplanar: intersect/union of
    // solids sharing a coplanar face region is a documented CSG limit
    // (duplicate coincident triangles, see src/csg.rs).
    // a: x[-1,1] y[-1,1] z[0,2]; b: x[0,2] y[-0.5,1.5] z[0.3,2.3].
    // Overlap: x[0,1] y[-0.5,1] z[0.3,2] = 1 x 1.5 x 1.7 = 2.55.
    // Union: 8 + 8 - 2.55 = 13.45.
    let scene = eval_script(
        r#"
        a = box(2, 2, 2) | move(0, 0, 1)
        b = box(2, 2, 2) | move(1, 0.5, 1.3) | intersect(a)
        c = box(2, 2, 2) | move(1, 0.5, 1.3) | union(a)
        "#,
    )
    .expect("intersect/union script must evaluate");
    let b = scene.get("b").unwrap();
    assert!((mesh_volume(&b.mesh) - 2.55).abs() < 0.01, "overlap is 2.55");
    let c = scene.get("c").unwrap();
    assert!((mesh_volume(&c.mesh) - 13.45).abs() < 0.01, "union is 8+8-2.55 = 13.45");
}

#[test]
fn tube_and_arc_via_script() {
    let src = std::fs::read_to_string(examples().join("tube_handle.atello"))
        .expect("tube_handle.atello must exist");
    let scene = eval_script(&src).expect("tube_handle must evaluate");
    let handle = scene.get("handle").expect("handle part must exist");
    assert!(handle.mesh.face_count() > 0);
    // Arc handle spans x -0.24..0.24, rises to z ~0.77 (apex through finial).
    let (lo, hi) = handle.mesh.bbox().unwrap();
    assert!((hi[0] - lo[0] - 0.51).abs() < 0.05, "handle spans ~0.51 in x");
    assert!(hi[2] > 0.75, "handle apex reaches the finial");
    // 12 grooves around the barrel via `radial` (v0.3.0): one tube is 80 faces.
    let grooves = scene.get("grooves").expect("grooves part must exist");
    assert_eq!(grooves.mesh.face_count(), 960, "12 grooves x 80 faces");
    // The 12 grooves ring the barrel: the bbox is symmetric in x and y.
    let (lo, hi) = grooves.mesh.bbox().unwrap();
    assert!((hi[0] - lo[0] - 0.742).abs() < 0.01, "grooves span ~0.742 in x");
    assert!((hi[1] - lo[1] - 0.742).abs() < 0.01, "grooves span ~0.742 in y");
    assert_eq!(scene.exported().len(), 12);
}

#[test]
fn extrude_holes_via_script() {
    let src = std::fs::read_to_string(examples().join("extrude_holes.atello"))
        .expect("extrude_holes.atello must exist");
    let scene = eval_script(&src).expect("extrude_holes must evaluate");
    let wall = scene.get("wall").expect("wall part must exist");
    assert_eq!(wall.mesh.face_count(), 68, "holed wall has 68 faces");
    // Wall 4x3x0.2 = 2.4 minus door (1x2.2x0.2=0.44) minus 2 windows
    // (0.5x1.0x0.2=0.1 each) = 2.4 - 0.44 - 0.2 = 1.76.
    let vol = mesh_volume(&wall.mesh);
    assert!((vol - 1.76).abs() < 0.01, "holed wall volume should be 1.76, got {vol:.4}");
}

#[test]
fn array_colors_via_script_writes_color_0() {
    let src = std::fs::read_to_string(examples().join("array_colors.atello"))
        .expect("array_colors.atello must exist");
    let scene = eval_script(&src).expect("array_colors must evaluate");
    let bricks = scene.get("bricks").expect("bricks part must exist");
    assert_eq!(bricks.mesh.colors.len(), bricks.mesh.positions.len());
    assert!(!bricks.mesh.colors.is_empty());
    // Copy 0 (first 36 verts) = palette[0] (0.60,0.36,0.25); copy 1 =
    // palette[1] (0.47,0.28,0.19); copy 3 cycles back to palette[0].
    let c0 = bricks.mesh.colors[0];
    assert!((c0[0] - 0.60).abs() < 1e-6 && (c0[1] - 0.36).abs() < 1e-6);
    let c1 = bricks.mesh.colors[36];
    assert!((c1[0] - 0.47).abs() < 1e-6 && (c1[1] - 0.28).abs() < 1e-6);
    let c3 = bricks.mesh.colors[108];
    assert!((c3[0] - 0.60).abs() < 1e-6, "palette cycles back to [0]");
    // Export and read COLOR_0 back from the GLB.
    let dir = std::env::temp_dir().join("atello-v2");
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("array_colors.glb");
    write_glb(&scene, &glb).expect("GLB export must succeed");
    let doc = gltf::Gltf::open(&glb).expect("GLB must parse");
    let mesh = doc.meshes().next().unwrap();
    let prim = mesh.primitives().next().unwrap();
    let reader = prim.reader(|_| Some(&doc.blob.as_ref().unwrap().as_slice()));
    let colors: Vec<[f32; 3]> = reader.read_colors(0).unwrap().into_rgb_f32().collect();
    assert_eq!(colors.len(), bricks.mesh.positions.len());
    // First colour in the GLB is linear sRGB(0.60,0.36,0.25) = (0.319,0.107,0.051).
    assert!((colors[0][0] - 0.319).abs() < 0.005, "COLOR_0 is linear");
}

#[test]
fn render_via_api_produces_a_readable_lantern() {
    let src = std::fs::read_to_string(examples().join("lantern.atello"))
        .expect("lantern.atello must exist");
    let scene = eval_script(&src).expect("lantern must evaluate");
    let png = render_png(&scene, 800, 800).expect("render must succeed");
    assert!(png.len() > 1000, "PNG must have real content");
    assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    // Decode it back and check it is not blank (a good fraction of pixels
    // differ from the cream background).
    let mut decoder = png::Decoder::new(std::io::Cursor::new(&png[..]));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().expect("PNG must decode");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("PNG buffer size")];
    let info = reader.next_frame(&mut buf).expect("PNG must have a frame");
    assert_eq!(info.width, 800);
    assert_eq!(info.height, 800);
    let bg: [u8; 3] = [245, 240, 230];
    let mut non_bg = 0usize;
    for px in buf.chunks_exact(4) {
        if (px[0] as i32 - bg[0] as i32).abs() > 12
            || (px[1] as i32 - bg[1] as i32).abs() > 12
            || (px[2] as i32 - bg[2] as i32).abs() > 12
        {
            non_bg += 1;
        }
    }
    let frac = non_bg as f64 / (800.0 * 800.0);
    assert!(frac > 0.05 && frac < 0.9, "render must show the object, frac={frac:.3}");
}
