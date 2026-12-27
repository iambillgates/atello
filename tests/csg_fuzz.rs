//! Reproducible, independent proptest streams. ATELLO_CSG_START selects a
//! zero-based case, ATELLO_CSG_CASES sets the number of consecutive cases.
mod csg_cases;
use atello::bevel::{bevel, feature_edges};
use atello::geom::{box_mesh, cone_mesh, cyl_mesh, extrude_mesh, sphere_mesh};
use atello::Mesh;
use csg_cases::check;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};
use std::env;
use std::process::Command;
use std::time::{Duration, Instant};

const SEED: u64 = 0x4154_454c_4c4f_2026;
const LIMIT: Duration = Duration::from_secs(5);

fn primitive(kind: usize, segs: usize) -> Mesh {
    match kind {
        0 => box_mesh(2., 1.8, 1.6),
        1 => cyl_mesh(1., 2., segs),
        2 => sphere_mesh(1., segs),
        3 => cone_mesh(1., if segs % 2 == 0 { 0. } else { 0.4 }, 2., segs),
        4 => extrude_mesh(
            &[(-1., -0.7), (0.5, -1.), (1., 0.), (0.6, 1.), (-0.9, 0.7)],
            -0.8,
            0.8,
        ),
        _ => {
            let b = box_mesh(2., 2., 2.);
            bevel(&b, &feature_edges(&b).unwrap(), 0.18, 1 + segs % 3).unwrap()
        }
    }
}

fn shape(kind: usize, p: &[u16], unit: f32, offset: f32) -> Mesh {
    let f = |i: usize| p[i] as f32 / 65535.;
    let mut m = primitive(kind, 6 + p[0] as usize % 7)
        .scaled(0.8 + f(1) * 0.4, 0.8 + f(2) * 0.4, 0.8 + f(3) * 0.4)
        .rotated(360. * f(4), 180. * f(5), 360. * f(6))
        .translated(
            offset + (f(7) - 0.5) * 0.26,
            (f(8) - 0.5) * 0.26,
            (f(9) - 0.5) * 0.26,
        );
    // A uniform change of units doesn't change normals.
    for v in &mut m.positions {
        *v = v.map(|x| x * unit);
    }
    m
}

fn run(id: usize, rim: bool) -> [usize; 3] {
    let mut seed = [0u8; 32];
    seed[..8].copy_from_slice(&SEED.to_le_bytes());
    seed[8..16].copy_from_slice(&(id as u64).to_le_bytes());
    let mut runner = TestRunner::new_with_rng(
        Default::default(),
        TestRng::from_seed(RngAlgorithm::ChaCha, &seed),
    );
    let p = any::<[u16; 22]>().new_tree(&mut runner).unwrap().current();
    // Stratify all 36 ordered primitive combinations. Each has an
    // inscribed ball around zero (even the 6-sided cone). The two small
    // translations keep zero strictly inside both. Offset 6 separates
    // their bounding balls. This gives a witness even for empty results.
    let (ka, kb) = (id / 6 % 6, id % 6);
    let unit = [1e-8, 1e-4, 1., 1e4, 1e8][p[20] as usize % 5];
    let far = !rim && p[21] % 11 == 0;
    let mut a = shape(ka, &p[..10], unit, 0.);
    let mut b = shape(kb, &p[10..20], unit, if far { 6. } else { 0. });
    if rim {
        // Move a different point strictly inside each convex primitive to
        // the origin. The open segment from zero to a vertex lies inside.
        for (m, word) in [(&mut a, p[3]), (&mut b, p[13])] {
            let q = m.positions[word as usize % m.vertex_count()];
            *m = m.translated(-0.85 * q[0], -0.85 * q[1], -0.85 * q[2]);
        }
    }
    // Put the larger volume first, guaranteeing nonempty difference.
    if atello::validate::validate(&a).signed_volume < atello::validate::validate(&b).signed_volume {
        std::mem::swap(&mut a, &mut b);
    }
    assert!(a.face_count() <= 256 && b.face_count() <= 256);
    check(&a, &b, [false, false, far]).map(|m| m.face_count())
}

fn number(name: &str, default: usize) -> usize {
    env::var(name)
        .map(|s| s.parse().unwrap())
        .unwrap_or(default)
}

#[test]
fn seeded_solid_pairs() {
    campaign("seeded_solid_pairs", false);
}

#[test]
fn seeded_offset_pairs() {
    campaign("seeded_offset_pairs", true);
}

fn campaign(test: &str, rim: bool) {
    if let Ok(s) = env::var("ATELLO_CSG_WORKER") {
        run(s.parse().unwrap(), rim);
        return;
    }
    let start = number("ATELLO_CSG_START", 0);
    let count = number("ATELLO_CSG_CASES", 72);
    assert!(count > 0);
    let mut worst = Duration::ZERO;
    #[cfg(target_os = "linux")]
    let mut peak_kib = 0;
    #[cfg(not(target_os = "linux"))]
    let peak_kib = "unavailable";
    let exe = env::current_exe().unwrap();
    for id in start..start + count {
        let now = Instant::now();
        // A separate worker makes hangs and allocator failures observable.
        // In the measured Linux run prlimit imposes a hard address-space cap.
        let mut cmd = if env::var_os("ATELLO_CSG_PRLIMIT").is_some() {
            let mut cmd = Command::new("prlimit");
            cmd.args(["--as=536870912", "--"]).arg(&exe);
            cmd
        } else {
            Command::new(&exe)
        };
        cmd.args(["--exact", test, "--nocapture"])
            .env("ATELLO_CSG_WORKER", id.to_string())
            .stdout(std::process::Stdio::null());
        let mut child = cmd.spawn().unwrap();
        loop {
            #[cfg(target_os = "linux")]
            if let Ok(status) = std::fs::read_to_string(format!("/proc/{}/status", child.id())) {
                if let Some(kib) = status.lines().find_map(|l| {
                    l.strip_prefix("VmHWM:")?
                        .split_whitespace()
                        .next()?
                        .parse::<usize>()
                        .ok()
                }) {
                    peak_kib = peak_kib.max(kib);
                    if kib > 256 * 1024 {
                        let _ = child.kill();
                        let _ = child.wait();
                        panic!("seed={SEED:#x}, case={id}: RSS above 256 MiB");
                    }
                }
            }
            if let Some(status) = child.try_wait().unwrap() {
                assert!(
                    status.success() && now.elapsed() <= LIMIT,
                    "seed={SEED:#x}, case={id}, {status}"
                );
                break;
            }
            if now.elapsed() > LIMIT {
                let _ = child.kill();
                let _ = child.wait();
                panic!("seed={SEED:#x}, case={id} exceeded {LIMIT:?}");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        worst = worst.max(now.elapsed());
    }
    eprintln!("{test}: seed={SEED:#x}, start={start}, pairs={count}, operations={}, slowest worker={worst:?}, deadline={LIMIT:?}, sampled peak RSS (Linux)={peak_kib} KiB",3*count);
}

#[test]
fn sphere_union_1310_contracts_subthreshold_corner() {
    eprintln!(
        "case 1310 [cut, union, intersect] faces = {:?}",
        run(1310, false)
    );
}

#[test]
fn cylinder_vs_bevel_11_bounds_remote_plane_growth() {
    eprintln!(
        "case 11 [cut, union, intersect] faces = {:?}",
        run(11, false)
    );
}
