//! PNG bytes from the unmodified Cumulative3 renderer, including compression.
#[path = "../benches/scenes/mod.rs"]
mod scenes;

use atello::render::render_png;
use std::process::Command;

fn check(name: &str, w: u32, h: u32, expected: &[u8]) {
    let image = render_png(&scenes::scene(name), w, h).unwrap();
    assert!(
        image == expected,
        "{name} {w}x{h}: first differing byte at {:?}, length {} vs {}",
        image.iter().zip(expected).position(|(a, b)| a != b),
        image.len(),
        expected.len()
    );
}

macro_rules! golden {
    ($name:literal, $w:literal, $h:literal) => {
        check(
            $name,
            $w,
            $h,
            include_bytes!(concat!(
                "render_golden/",
                $name,
                "-",
                stringify!($w),
                "x",
                stringify!($h),
                ".png"
            )),
        )
    };
}

#[test]
fn empty_background_and_single_coloured_triangle() {
    golden!("empty", 113, 91);
    golden!("triangle", 111, 93);
}

#[test]
fn wind_crosses_frame_and_light_bounds() {
    golden!("edge", 65, 137);
    golden!("clip", 97, 103);

    // Require that the fixture really reaches the clipping boundary.
    let clipped = include_bytes!("render_golden/clip-97x103.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(clipped))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgb).unwrap();
    assert!(rgb
        .chunks_exact(97 * 3)
        .any(|row| row[96 * 3..] != rgb[..3]));
}

#[test]
fn later_triangle_wins_coplanar_tie() {
    golden!("ties", 159, 127);
}

#[test]
fn both_sides_of_supersampling_switch() {
    golden!("small", 192, 192);
    golden!("small", 1601, 37);
}

#[test]
fn mixed_patterns_instances_and_alpha_shadows() {
    // Separate processes keep the thread setting local to this test. Non-divisible
    // strip heights and different schedules must match the same pre-patch bytes.
    if std::env::var_os("ATELLO_TEST_CHILD").is_some() {
        golden!("mixed", 193, 151);
        return;
    }
    for threads in ["1", "2", "7"] {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mixed_patterns_instances_and_alpha_shadows"])
            .env("ATELLO_TEST_CHILD", "1")
            .env("ATELLO_RENDER_THREADS", threads)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{threads} worker(s): {}{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
    }
}

#[test]
fn extreme_aspect_ratios_and_partial_strips() {
    let scene = scenes::scene("triangle");
    for (w, h) in [
        (1, 1),
        (1, 65535),
        (65535, 1),
        (17, 1600),
        (1600, 17),
        (33, 4097),
        (4097, 33),
        (1600, 1600), // largest 2x2 supersampled frame
    ] {
        let png = render_png(&scene, w, h).unwrap();
        let header = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        assert_eq!((header.info().width, header.info().height), (w, h));
    }
    for (w, h) in [(0, 1), (1, 0), (1, u32::MAX), (u32::MAX, u32::MAX)] {
        assert!(render_png(&scene, w, h).is_err());
    }
}
