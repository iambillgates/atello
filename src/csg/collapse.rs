//! Resolve tiny corner triangles after conversion to f32. Deleting a
//! small face in isolation leaves a hole. Instead contract a short edge
//! across its entire star, only when the link and winding allow it.
use glam::DVec3;
use std::collections::BTreeSet;

fn cross(p: &[DVec3], [a, b, c]: [usize; 3]) -> DVec3 {
    (p[b] - p[a]).cross(p[c] - p[a])
}

fn distinct([a, b, c]: [usize; 3]) -> bool {
    a != b && b != c && c != a
}

fn safe(ids: &[usize], p: &[DVec3], from: usize, to: usize, min_area: f64) -> bool {
    let mut links = [BTreeSet::new(), BTreeSet::new()];
    let mut opposite = BTreeSet::new();
    let mut remaining = BTreeSet::new();
    let mut removed = 0;
    for &t in ids.as_chunks::<3>().0 {
        if !distinct(t) {
            continue;
        }
        let (a, b) = (t.contains(&from), t.contains(&to));
        if !a && !b {
            continue;
        }
        if a {
            links[0].extend(t);
        }
        if b {
            links[1].extend(t);
        }
        if a && b {
            removed += 1;
            opposite.extend(t);
        } else {
            let mut next = t.map(|i| if i == from { to } else { i });
            if a {
                let new = cross(p, next);
                if new.length() <= min_area || cross(p, t).dot(new) <= 0. {
                    return false;
                }
            }
            next.sort_unstable();
            if !remaining.insert(next) {
                return false;
            }
        }
    }
    // Include the two endpoints in all three sets.
    removed == 2 && opposite.len() == 4 && links[0].intersection(&links[1]).eq(opposite.iter())
}

pub(super) fn tiny_corners(ids: &mut [usize], p: &[DVec3], span: f64) {
    let min_area = span * span * 1e-12;
    for i in 0..ids.len() / 3 {
        let t = ids.as_chunks::<3>().0[i];
        if !distinct(t) || cross(p, t).length() > min_area {
            continue;
        }
        let [a, b, c] = t;
        let mut edges = [(a, b), (b, c), (c, a)];
        let length = |(i, j): (usize, usize)| p[i].distance_squared(p[j]);
        edges.sort_by(|&x, &y| length(x).total_cmp(&length(y)));
        for (x, y) in edges {
            // Twice the linear size of a threshold-area triangle.
            if length((x, y)) > 4. * min_area {
                break;
            }
            if let Some((from, to)) = [(x, y), (y, x)]
                .into_iter()
                .find(|&(u, v)| safe(ids, p, u, v, min_area))
            {
                for id in ids.iter_mut() {
                    if *id == from {
                        *id = to;
                    }
                }
                break;
            }
        }
    }
}
