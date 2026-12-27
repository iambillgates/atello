//! The three outgoing edges of a corner are ordered around the vertex.
//! The right face of each edge is the left face of the next. Rotate this
//! cycle so the selected edges come first.
use super::{arc, edge, emit, Bevel};
use glam::DVec3;

#[derive(Clone, Copy)]
struct Leg {
    to: usize,
    axis: DVec3,
    angle: f64,
    left: usize,
    // Intersection of the two (possibly offset) lines in the left face.
    start: DVec3,
}

impl Bevel<'_> {
    pub(super) fn corner(&mut self, v: usize) -> Result<(), String> {
        let s = &self.solid;
        let neighbours = &s.neighbours[v];
        let selected = |w| self.selected.contains(&edge(v, w));
        let count = neighbours.iter().filter(|&&w| selected(w)).count();
        if count == 0 {
            return Ok(());
        }
        let &[mut i, mut j, mut k] = neighbours.as_slice() else {
            return Err(format!(
                "vertex {v} needs exactly three incident feature edges"
            ));
        };
        let left = |w| s.sides[&(v, w)];
        let right = |w| s.sides[&(w, v)];
        if right(i) != left(j) {
            std::mem::swap(&mut j, &mut k);
        }
        if right(i) != left(j) || right(j) != left(k) || right(k) != left(i) {
            return Err(format!("inconsistent face cycle at vertex {v}"));
        }
        for _ in 0..3 {
            if selected(i) && (count == 3 || !selected(k)) {
                break;
            }
            (i, j, k) = (j, k, i);
        }
        let p = s.points[v];
        let ray = |w: usize| (s.points[w] - p).normalize();
        let leg = |w, u| -> Result<Leg, String> {
            let normal = s.faces[left(w)].normal;
            let angle = normal.angle_between(s.faces[right(w)].normal);
            if selected(w) && !(1e-5..=std::f64::consts::PI - 1e-5).contains(&angle) {
                return Err(format!("edge ({v},{w}) is too flat or folded"));
            }
            // Find the intersection by walking width / sin on the
            // opposite ray. Negative sine handles a reflex face angle.
            let sin = ray(w).cross(ray(u)).dot(normal);
            if sin.abs() < 1e-6 {
                return Err(format!("singular corner at vertex {v}"));
            }
            let mut start = p;
            if selected(w) {
                start += ray(u) * (self.width / sin);
            }
            if selected(u) {
                start += ray(w) * (self.width / sin);
            }
            Ok(Leg {
                to: w,
                axis: ray(w),
                angle,
                left: left(w),
                start,
            })
        };
        let legs = [leg(i, k)?, leg(j, i)?, leg(k, j)?];
        for l in legs {
            self.paths.insert((v, l.left), vec![l.start]);
        }
        match count {
            1 => self.single(v, legs),
            2 => self.pair(v, legs),
            _ => self.triple(v, legs),
        }
    }

    fn single(&mut self, v: usize, [i, j, k]: [Leg; 3]) -> Result<(), String> {
        let p = self.solid.points[v];
        let (mut a, mut b) = (i.start, j.start);
        // On a shallow polygonal rim a miter can run past the next
        // vertex. End the strip at the original longitudinal station
        // and join it to a point on the adjacent side. Reserve at least
        // half that side even if both ends need this treatment.
        let mut tip = None;
        for (f, end, adjacent) in [(i.left, &mut a, k), (j.left, &mut b, j)] {
            let t = (*end - p).dot(i.axis);
            if t < -self.width && (*end - p).dot(adjacent.axis) > 0.0 {
                if tip.is_some() {
                    return Err(format!("two shallow returns at vertex {v}"));
                }
                let len = p.distance(self.solid.points[adjacent.to]);
                let q = p + adjacent.axis * self.width.min(len * 0.25);
                *end -= i.axis * t;
                let path = if f == i.left {
                    vec![q, *end]
                } else {
                    vec![*end, q]
                };
                self.paths.insert((v, f), path);
                tip = Some((f, q));
            }
        }
        let profile = arc(p, a, b, i.angle, self.segments);
        let path = if let Some((f, q)) = tip {
            for pair in profile.windows(2) {
                emit(&mut self.out, self.colors, [q, pair[1], pair[0]], [v; 3])?;
            }
            if f == i.left {
                vec![b, q]
            } else {
                vec![q, a]
            }
        } else {
            profile.iter().rev().copied().collect()
        };
        self.paths.insert((v, k.left), path);
        self.profiles.insert((v, i.to), profile);
        Ok(())
    }

    fn pair(&mut self, v: usize, [i, j, k]: [Leg; 3]) -> Result<(), String> {
        let p = self.solid.points[v];
        let eps = self.solid.eps;
        // Profiles a -> b and b -> c share b on the common face.
        // a and c lie on the unselected edge k.
        let (mut a, b, mut c) = (i.start, j.start, k.start);
        if a.distance(c) <= eps * 4.0 && (i.angle - j.angle).abs() <= 1e-4 {
            // Share exact samples along the miter despite input roundoff.
            self.paths.insert((v, k.left), vec![a]);
            let profile = arc(p, a, b, i.angle, self.segments);
            self.profiles
                .insert((v, j.to), profile.iter().rev().copied().collect());
            self.profiles.insert((v, i.to), profile);
            return Ok(());
        }
        // Different dihedrals (e.g. cylinder side and rim). Split the
        // longer remaining boundary at the shorter one to avoid a
        // T-junction, or end a shallow rim locally as in single().
        let (da, dc) = ((a - p).dot(k.axis), (c - p).dot(k.axis));
        if da <= 0.0 || dc <= 0.0 || (da - dc).abs() <= eps {
            return Err(format!(
                "selected edges at vertex {v} have incompatible miters"
            ));
        }
        let ta = (a - p).dot(i.axis);
        let tc = (c - p).dot(j.axis);
        let face = if ta < -self.width {
            a -= i.axis * ta;
            i.left
        } else if tc < -self.width {
            c -= j.axis * tc;
            k.left
        } else if da < dc {
            i.left
        } else {
            k.left
        };
        self.paths.insert((v, face), vec![c, a]);
        let first = arc(p, a, b, i.angle, self.segments);
        let mut second = arc(p, c, b, j.angle, self.segments);
        for h in 0..self.segments {
            emit(
                &mut self.out,
                self.colors,
                [first[h], second[h], first[h + 1]],
                [v; 3],
            )?;
            if h + 1 < self.segments {
                emit(
                    &mut self.out,
                    self.colors,
                    [first[h + 1], second[h], second[h + 1]],
                    [v; 3],
                )?;
            }
        }
        second.reverse();
        self.profiles.insert((v, i.to), first);
        self.profiles.insert((v, j.to), second);
        Ok(())
    }

    fn triple(&mut self, v: usize, legs: [Leg; 3]) -> Result<(), String> {
        let p = self.solid.points[v];
        let mut center = DVec3::ZERO;
        for (index, l) in legs.iter().enumerate() {
            let (a, b) = (l.start, legs[(index + 1) % 3].start);
            let mut profile = arc(p, a, b, l.angle, self.segments);
            // Keep the longitudinal setback on each rounded strip.
            for (i, q) in profile.iter_mut().enumerate().take(self.segments).skip(1) {
                let station = a.lerp(b, i as f64 / self.segments as f64);
                *q += l.axis * (station - *q).dot(l.axis);
            }
            center += profile.iter().take(self.segments).copied().sum::<DVec3>();
            self.profiles.insert((v, l.to), profile);
        }
        if self.segments == 1 {
            let [a, b, c] = legs.map(|l| l.start);
            return emit(&mut self.out, self.colors, [c, b, a], [v; 3]);
        }
        center /= (3 * self.segments) as f64;
        if legs
            .iter()
            .all(|l| (l.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-5)
        {
            // On an orthogonal corner put the fan centre on the
            // same sphere as all boundary samples.
            center = p + (center - p).normalize() * (3.0_f64.sqrt() - 1.0) * self.width;
        }
        for l in legs {
            for pair in self.profiles[&(v, l.to)].windows(2) {
                emit(
                    &mut self.out,
                    self.colors,
                    [center, pair[1], pair[0]],
                    [v; 3],
                )?;
            }
        }
        Ok(())
    }
}
