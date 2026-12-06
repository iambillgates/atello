//! Extra coverage for `atello::holes::extrude_mesh_holes`: concave outers,
//! round-ish and multiple holes, holes near the boundary, two doors,
//! and degenerate hole shapes. Each case checks exact volume (within 2%)
//! and watertightness (every edge shared by exactly 2 triangles).
use atello::holes::extrude_mesh_holes;
use atello::mesh::Mesh;
use std::collections::HashMap;

fn signed_volume(mesh: &Mesh) -> f64 {
    let mut v = 0.0f64;
    for tri in mesh.indices.chunks_exact(3) {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        let cx = b[1] as f64 * c[2] as f64 - b[2] as f64 * c[1] as f64;
        let cy = b[2] as f64 * c[0] as f64 - b[0] as f64 * c[2] as f64;
        let cz = b[0] as f64 * c[1] as f64 - b[1] as f64 * c[0] as f64;
        v += (a[0] as f64 * cx + a[1] as f64 * cy + a[2] as f64 * cz) / 6.0;
    }
    v
}

fn qkey(p: [f32; 3]) -> (i64, i64, i64) {
    (
        (p[0] * 1e4).round() as i64,
        (p[1] * 1e4).round() as i64,
        (p[2] * 1e4).round() as i64,
    )
}

fn watertight(mesh: &Mesh) -> bool {
    let mut counts: HashMap<((i64, i64, i64), (i64, i64, i64)), usize> = HashMap::new();
    for tri in mesh.indices.chunks_exact(3) {
        let vs = [
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        ];
        for e in 0..3 {
            let a = qkey(vs[e]);
            let b = qkey(vs[(e + 1) % 3]);
            let edge = if a <= b { (a, b) } else { (b, a) };
            *counts.entry(edge).or_insert(0) += 1;
        }
    }
    counts.values().all(|&c| c == 2)
}

fn check(name: &str, mesh: &Mesh, expected_vol: f64) {
    let v = signed_volume(mesh);
    let wt = watertight(mesh);
    println!(
        "{name}: faces={} vol={:.4} expected={:.4} watertight={} {}",
        mesh.face_count(),
        v,
        expected_vol,
        wt,
        if (v - expected_vol).abs() < 0.02 * expected_vol && wt {
            "OK"
        } else {
            "MISMATCH"
        }
    );
    // Print-only checks used to let a wrong volume pass silently; assert.
    assert!(wt, "{name}: mesh is not watertight");
    assert!(
        (v - expected_vol).abs() < 0.02 * expected_vol,
        "{name}: volume {v:.4} != {expected_vol:.4} (within 2%)"
    );
}

#[test]
fn stress_probes() {
    // L-shaped outer with a hole in each bar.
    let l_outer = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0), (2.0, 4.0), (0.0, 4.0)];
    let h1 = vec![(2.5, 0.5), (3.5, 0.5), (3.5, 1.5), (2.5, 1.5)];
    let h2 = vec![(0.5, 2.5), (1.5, 2.5), (1.5, 3.5), (0.5, 3.5)];
    let m = extrude_mesh_holes(&l_outer, &[h1, h2], 0.0, 0.2);
    // Outer area 12, holes 1 + 1 -> (12 - 2) * 0.2 = 2.0.
    check("L-shape 2 holes", &m, 2.0);

    // Octagonal (round-ish) hole.
    let outer = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)];
    let mut oct = Vec::new();
    for i in 0..8 {
        let a = std::f32::consts::PI * (i as f32) / 4.0;
        oct.push((2.0 + 0.5 * a.cos(), 1.5 + 0.5 * a.sin()));
    }
    let m = extrude_mesh_holes(&outer, &[oct], 0.0, 0.2);
    // Octagon area (r=0.5): 2*sqrt(2)*r^2 = 0.7071 -> (12 - 0.7071) * 0.2 = 2.2586.
    check("octagon hole", &m, 2.2586);

    // Four small windows in a row.
    let wins: Vec<Vec<(f32, f32)>> = (0..4)
        .map(|i| {
            let x = 0.3 + i as f32 * 0.95;
            vec![(x, 1.2), (x + 0.5, 1.2), (x + 0.5, 2.2), (x, 2.2)]
        })
        .collect();
    let m = extrude_mesh_holes(&outer, &wins, 0.0, 0.2);
    // (12 - 4*0.5) * 0.2 = 2.0.
    check("4 windows", &m, 2.0);

    // Hole very close to the boundary (0.05 gap).
    let near = vec![(0.05, 1.2), (0.55, 1.2), (0.55, 2.2), (0.05, 2.2)];
    let m = extrude_mesh_holes(&outer, &[near], 0.0, 0.2);
    check("hole 0.05 from edge", &m, (12.0 - 0.5) * 0.2);

    // Two doors (two notches) + a window.
    let door2 = vec![(3.0, 0.0), (3.8, 0.0), (3.8, 2.0), (3.0, 2.0)];
    let door1 = vec![(0.2, 0.0), (1.0, 0.0), (1.0, 2.0), (0.2, 2.0)];
    let win = vec![(1.8, 1.2), (2.4, 1.2), (2.4, 2.2), (1.8, 2.2)];
    let m = extrude_mesh_holes(&outer, &[door1, door2, win], 0.0, 0.2);
    // Doors: 0.8*2.0 = 1.6 each; window 0.6 -> (12 - 1.6 - 1.6 - 0.6) * 0.2 = 1.64.
    check("two doors + window", &m, 1.64);

    // Concave outer (arrow/chevron) with a hole in the middle.
    let chev = vec![
        (0.0, 0.0),
        (4.0, 0.0),
        (4.0, 3.0),
        (2.0, 1.5),
        (0.0, 3.0),
    ];
    let h = vec![(1.5, 0.5), (2.5, 0.5), (2.5, 1.0), (1.5, 1.0)];
    let m = extrude_mesh_holes(&chev, &[h], 0.0, 0.2);
    // Outer area: 4*3 - triangle (4,3),(2,1.5),(0,3) = 12 - 3 = 9; hole 0.5 -> 8.5*0.2 = 1.7.
    check("chevron outer + hole", &m, 1.7);

    // Bowtie (self-intersecting) hole: signed area ~0, so it is dropped.
    let bowtie = vec![(1.0, 1.0), (2.0, 2.0), (2.0, 1.0), (1.0, 2.0)];
    let m = extrude_mesh_holes(&outer, &[bowtie], 0.0, 0.2);
    check("bowtie hole (dropped)", &m, 12.0 * 0.2);

    // Hole with a duplicated closing point (first == last).
    let closed = vec![(0.6, 1.2), (1.1, 1.2), (1.1, 2.2), (0.6, 2.2), (0.6, 1.2)];
    let m = extrude_mesh_holes(&outer, &[closed], 0.0, 0.2);
    check("hole with closing duplicate", &m, (12.0 - 0.5) * 0.2);
}
