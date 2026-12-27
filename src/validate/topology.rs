//! Edge incidence, vertex links and edge-connected components.
use super::{Face, IssueKind::*, Location, ValidationReport};

struct Sets(Vec<usize>);

impl Sets {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
    }
}

struct Side {
    key: [usize; 2],
    // Face-local corner ids in the same order as the sorted endpoints.
    corners: [usize; 2],
    reversed: bool,
}

pub(super) fn check(faces: &[Face], n: usize, r: &mut ValidationReport) -> Vec<usize> {
    let mut sides = Vec::with_capacity(faces.len() * 3);
    for (i, face) in faces.iter().enumerate() {
        for k in 0..3 {
            let next = (k + 1) % 3;
            let mut key = [face.tri.ids[k], face.tri.ids[next]];
            let mut corners = [3 * i + k, 3 * i + next];
            let reversed = key[0] > key[1];
            if reversed {
                key.swap(0, 1);
                corners.swap(0, 1);
            }
            sides.push(Side {
                key,
                corners,
                reversed,
            });
        }
    }
    sides.sort_unstable_by_key(|s| s.key);

    let mut shells = Sets::new(faces.len());
    let mut links = Sets::new(sides.len());
    let mut bad = vec![false; n];
    for group in sides.chunk_by(|a, b| a.key == b.key) {
        r.edges += 1;
        let first = &group[0];
        for side in &group[1..] {
            shells.join(first.corners[0] / 3, side.corners[0] / 3);
        }
        let edge = Location::Edge(first.key);
        if let [a, b] = group {
            if a.reversed == b.reversed {
                r.record(InconsistentWinding, edge);
            }
            for k in 0..2 {
                links.join(a.corners[k], b.corners[k]);
            }
        } else {
            r.record(
                if group.len() == 1 {
                    BoundaryEdge
                } else {
                    NonManifoldEdge
                },
                edge,
            );
            for v in first.key {
                bad[v] = true;
            }
        }
    }
    // Each corner is one arc of the link. A two-sided edge connects
    // corresponding arc ends. With degree two everywhere, connectivity
    // and at least three arcs distinguish a single cycle from a bow tie
    // or two coincident faces. Winding is tested separately above.
    let mut first_arc = vec![None; n];
    let mut degree = vec![0usize; n];
    let mut components = Vec::with_capacity(faces.len());
    for (i, face) in faces.iter().enumerate() {
        let root = shells.find(i);
        r.shells += usize::from(root == i);
        components.push(root);
        for (k, &v) in face.tri.ids.iter().enumerate() {
            let arc = links.find(3 * i + k);
            bad[v] |= *first_arc[v].get_or_insert(arc) != arc;
            degree[v] += 1;
        }
    }
    for (v, &count) in degree.iter().enumerate() {
        if count > 0 {
            r.welded_vertices += 1;
            if count < 3 || bad[v] {
                r.record(NonManifoldVertex, Location::Vertex(v));
            }
        }
    }
    r.euler_characteristic = r.welded_vertices as i64 - r.edges as i64 + faces.len() as i64;
    r.manifold_edges =
        r.complete && r.issue_count(BoundaryEdge) + r.issue_count(NonManifoldEdge) == 0;
    r.manifold_vertices = r.complete && r.issue_count(NonManifoldVertex) == 0;
    r.watertight = r.manifold_edges && r.issue_count(InconsistentWinding) == 0;
    components
}
