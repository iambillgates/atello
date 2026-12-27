use atello::{eval_script, eval_script_lod};

#[test]
fn scatter_deterministic_and_prefix_stable() {
    let s = "r = sphere(0.3, segs=8) | move(0,0,0.3)\n\
             a = r | scatter(10, seed=99, area=(8,8), min_dist=1.0, scale=(0.6,1.4)) | mat(\"m\")\n";
    let a = eval_script(s).unwrap();
    let b = eval_script(s).unwrap();
    assert_eq!(a.parts[1].mesh.positions, b.parts[1].mesh.positions);
    // min_dist honoured: copy centres (bbox per copy chunk) separated
    let s20 = s.replace("scatter(10", "scatter(20");
    let c = eval_script(&s20).unwrap();
    let per = a.parts[1].mesh.vertex_count() / 10;
    assert_eq!(
        a.parts[1].mesh.positions,
        c.parts[1].mesh.positions[..per * 10].to_vec(),
        "first 10 copies must not move when n grows"
    );
}

#[test]
fn scatter_instances_and_bake_match() {
    let base = "r = box(0.4,0.4,1.0) | move(0,0,0.5)\n";
    let inst = eval_script(&format!(
        "{base}a = r | scatter(25, seed=3, area=(9,9), scale=(0.7,1.3), tilt=4, instances=true) | mat(\"m\")\n"
    )).unwrap();
    let baked = eval_script(&format!(
        "{base}a = r | scatter(25, seed=3, area=(9,9), scale=(0.7,1.3), tilt=4) | mat(\"m\")\n"
    )).unwrap();
    assert_eq!(inst.parts[1].mesh.instances.len(), 25);
    assert_eq!(inst.effective_vertices(), baked.total_vertices());
    let expanded = inst.parts[1].mesh.bake();
    assert_eq!(expanded.positions.len(), baked.parts[1].mesh.positions.len());
    for (x, y) in expanded.positions.iter().zip(&baked.parts[1].mesh.positions) {
        for i in 0..3 { assert!((x[i] - y[i]).abs() < 1e-5); }
    }
    // bbox accounts for instances
    let (lo, hi) = inst.parts[1].mesh.bbox().unwrap();
    assert!(hi[0] - lo[0] > 5.0);
}

#[test]
fn scatter_errors_when_too_dense() {
    let s = "r = sphere(0.3, segs=6)\na = r | scatter(50, seed=1, area=(1,1), min_dist=2.0) | mat(\"m\")\n";
    assert!(eval_script(s).is_err());
}

#[test]
fn tapered_tube_radii_and_r0_r1() {
    let s = "h = tube(points=[(0,0,0),(0,0,1),(0.3,0,2)], radii=[0.3,0.18,0.02], segs=10) | mat(\"m\")\n";
    let sc = eval_script(s).unwrap();
    let (lo, hi) = sc.parts[0].mesh.bbox().unwrap();
    assert!((hi[0] - 0.3).abs() < 0.05, "tip near x=0.3, got {}", hi[0]);
    assert!(lo[0] < -0.28, "base radius 0.3, got {}", lo[0]);
    let s2 = "h = tube(points=[(0,0,0),(0,0,2)], r0=0.4, r1=0.05, segs=10) | mat(\"m\")\n";
    let sc2 = eval_script(s2).unwrap();
    let top: Vec<_> = sc2.parts[0].mesh.positions.iter().filter(|p| p[2] > 1.99).collect();
    assert!(top.iter().all(|p| p[0].abs() <= 0.051 && p[1].abs() <= 0.051));
}

#[test]
fn array_jitter_seeded() {
    let s = "b = box(0.4,0.2,0.14) | move(0,0,0.07)\n\
             w = b | array(8, step=(0.45,0,0), seed=5, jitter_pos=0.02, jitter_rot=3, jitter_scale=(0.9,1.1)) | mat(\"m\")\n";
    let a = eval_script(s).unwrap();
    let b = eval_script(s).unwrap();
    assert_eq!(a.parts[1].mesh.positions, b.parts[1].mesh.positions);
    let plain = eval_script(&s.replace(", seed=5, jitter_pos=0.02, jitter_rot=3, jitter_scale=(0.9,1.1)", "")).unwrap();
    assert_ne!(a.parts[1].mesh.positions, plain.parts[1].mesh.positions);
}

#[test]
fn lod_scales_segs() {
    let s = "a = sphere(1.0, segs=32) | mat(\"m\")\nb = cyl(0.5, 2.0, segs=32) | mat(\"m\")\n";
    let full = eval_script(s).unwrap();
    let half = eval_script_lod(s, 0.5).unwrap();
    let quarter = eval_script_lod(s, 0.25).unwrap();
    assert!(half.total_vertices() < full.total_vertices());
    assert!(quarter.total_vertices() < half.total_vertices());
    // positions/bbox roughly preserved
    let (lo, hi) = quarter.bbox().unwrap();
    assert!((hi[2] - lo[2] - 2.0).abs() < 0.01);
}
