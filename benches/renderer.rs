//! cargo bench --bench renderer -- [repeat-count] [directory for PNGs]
mod scenes;
use atello::render::render_png;
use std::{env, fs, path::PathBuf, time::Instant};

fn main() {
    let mut args = env::args().skip(1).filter(|s| s != "--bench");
    let repeats: usize = args.next().map(|s| s.parse().unwrap()).unwrap_or(7);
    let dir = args.next().map(PathBuf::from);
    if let Some(d) = &dir {
        fs::create_dir_all(d).unwrap();
    }
    println!("scene,width,height,parts,triangles,run,ms,bytes");
    for (name, w, h) in [
        ("small", 192, 192),
        ("foliage", 800, 800),
        ("parts", 800, 800),
        ("dense", 800, 800),
        ("house", 800, 800),
        ("mixed", 193, 151),
        ("triangle", 111, 93),
        ("edge", 65, 137),
        ("clip", 97, 103),
        ("ties", 159, 127),
        ("empty", 113, 91),
        ("small", 1601, 37),
    ] {
        let scene = scenes::scene(name);
        let reference = render_png(&scene, w, h).unwrap();
        if let Some(d) = &dir {
            fs::write(d.join(format!("{name}-{w}x{h}.png")), &reference).unwrap();
        }
        if w == 1601 || !matches!(name, "small" | "foliage" | "parts" | "dense" | "house") {
            continue;
        }
        for run in 1..=repeats {
            let start = Instant::now();
            let png = render_png(&scene, w, h).unwrap();
            let ms = start.elapsed().as_secs_f64() * 1000.;
            assert!(png == reference, "unstable output for {name}");
            println!(
                "{name},{w},{h},{},{},{run},{ms:.6},{}",
                scene.exported().len(),
                scene.effective_faces(),
                png.len()
            );
        }
    }
}
