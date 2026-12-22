use std::collections::HashMap;

use arch_schema::{Point2, Segment2};
use rstar::{RTree, RTreeObject, AABB};

/// R-Tree indexed 2D segment with AABB expanded by `pad` for tolerance queries.
#[derive(Debug, Clone, Copy)]
pub struct IndexedSeg {
    pub idx: usize,
    pub seg: Segment2,
    pub pad: f64,
}

impl IndexedSeg {
    #[inline]
    pub fn new(idx: usize, seg: Segment2, pad: f64) -> Self {
        Self { idx, seg, pad }
    }
}

impl RTreeObject for IndexedSeg {
    type Envelope = AABB<[f64; 2]>;

    #[inline]
    fn envelope(&self) -> Self::Envelope {
        let x0 = self.seg.start.x.min(self.seg.end.x) - self.pad;
        let y0 = self.seg.start.y.min(self.seg.end.y) - self.pad;
        let x1 = self.seg.start.x.max(self.seg.end.x) + self.pad;
        let y1 = self.seg.start.y.max(self.seg.end.y) + self.pad;
        AABB::from_corners([x0, y0], [x1, y1])
    }
}

/// R-Tree indexed 2D point.
#[derive(Debug, Clone, Copy)]
pub struct IndexedPoint {
    pub idx: usize,
    pub pt: Point2,
}

impl RTreeObject for IndexedPoint {
    type Envelope = AABB<[f64; 2]>;

    #[inline]
    fn envelope(&self) -> Self::Envelope {
        AABB::from_point([self.pt.x, self.pt.y])
    }
}

/// R-Tree indexed graph edge `(u, v)` with cached endpoints for fast parallel-wall / overlap queries.
#[derive(Debug, Clone, Copy)]
pub struct IndexedEdge {
    pub u: usize,
    pub v: usize,
    pub p0: Point2,
    pub p1: Point2,
}

impl RTreeObject for IndexedEdge {
    type Envelope = AABB<[f64; 2]>;

    #[inline]
    fn envelope(&self) -> Self::Envelope {
        AABB::from_corners(
            [self.p0.x.min(self.p1.x), self.p0.y.min(self.p1.y)],
            [self.p0.x.max(self.p1.x), self.p0.y.max(self.p1.y)],
        )
    }
}

/// Build an R-Tree over segments with optional padding.
pub fn build_segment_rtree(segs: &[Segment2], pad: f64) -> RTree<IndexedSeg> {
    let items: Vec<IndexedSeg> = segs
        .iter()
        .enumerate()
        .map(|(idx, &seg)| IndexedSeg::new(idx, seg, pad))
        .collect();
    RTree::bulk_load(items)
}

/// Compute exact T-junction, crossing, and collinear endpoint split parameters `t in [0, 1]`
/// for every segment in `O(N log N + K)` using an R-Tree instead of `O(N^2)` pairwise scans.
pub fn compute_segment_splits_rtree(segs: &[Segment2], tol: f64) -> Vec<Vec<f64>> {
    let n = segs.len();
    let mut split_ts: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; n];
    if n < 2 {
        return split_ts;
    }

    // Pad each entry by `tol` so querying with `tol`-padded AABB catches all intersections within `2*tol`.
    let tree = build_segment_rtree(segs, tol);

    for i in 0..n {
        let a1 = segs[i].start;
        let a2 = segs[i].end;
        let ax = a2.x - a1.x;
        let ay = a2.y - a1.y;
        let alen2 = ax * ax + ay * ay;
        if alen2 < 1e-6 {
            continue;
        }
        let alen = alen2.sqrt();
        let env = AABB::from_corners(
            [a1.x.min(a2.x) - tol, a1.y.min(a2.y) - tol],
            [a1.x.max(a2.x) + tol, a1.y.max(a2.y) + tol],
        );

        for cand in tree.locate_in_envelope_intersecting(&env) {
            let j = cand.idx;
            if j <= i {
                continue;
            }
            let b1 = segs[j].start;
            let b2 = segs[j].end;
            let bx = b2.x - b1.x;
            let by = b2.y - b1.y;
            let blen2 = bx * bx + by * by;
            if blen2 < 1e-6 {
                continue;
            }
            let blen = blen2.sqrt();
            let denom = ax * by - ay * bx;

            if denom.abs() > 1e-6 {
                let rx = b1.x - a1.x;
                let ry = b1.y - a1.y;
                let t = (rx * by - ry * bx) / denom;
                let u = (rx * ay - ry * ax) / denom;
                let et = tol / alen;
                let eu = tol / blen;
                if t >= -et && t <= 1.0 + et && u >= -eu && u <= 1.0 + eu {
                    split_ts[i].push(t.clamp(0.0, 1.0));
                    split_ts[j].push(u.clamp(0.0, 1.0));
                }
            } else {
                let tol2 = tol * tol;
                for pt in [b1, b2] {
                    let t = ((pt.x - a1.x) * ax + (pt.y - a1.y) * ay) / alen2;
                    if t > 0.0 && t < 1.0 {
                        let px = a1.x + t * ax;
                        let py = a1.y + t * ay;
                        let dx = pt.x - px;
                        let dy = pt.y - py;
                        if dx * dx + dy * dy < tol2 {
                            split_ts[i].push(t);
                        }
                    }
                }
                for pt in [a1, a2] {
                    let u = ((pt.x - b1.x) * bx + (pt.y - b1.y) * by) / blen2;
                    if u > 0.0 && u < 1.0 {
                        let px = b1.x + u * bx;
                        let py = b1.y + u * by;
                        let dx = pt.x - px;
                        let dy = pt.y - py;
                        if dx * dx + dy * dy < tol2 {
                            split_ts[j].push(u);
                        }
                    }
                }
            }
        }
    }

    split_ts
}

/// Grid-hashed 2D node merger with `O(1)` amortized snap queries (replaces `O(V)` linear scan).
pub struct SpatialNodePool {
    pub nodes: Vec<Point2>,
    tol: f64,
    tol2: f64,
    inv_cell: f64,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl SpatialNodePool {
    pub fn new(tol: f64) -> Self {
        let cell = tol.max(1e-4);
        Self {
            nodes: Vec::new(),
            tol,
            tol2: tol * tol,
            inv_cell: 1.0 / cell,
            grid: HashMap::new(),
        }
    }

    #[inline]
    fn cell_of(&self, p: Point2) -> (i64, i64) {
        (
            (p.x * self.inv_cell).floor() as i64,
            (p.y * self.inv_cell).floor() as i64,
        )
    }

    /// Return the existing node id within `tol` (preferring lowest index for determinism),
    /// or insert a new node.
    #[inline]
    pub fn get_or_insert(&mut self, p: Point2) -> usize {
        let (cx, cy) = self.cell_of(p);
        let mut best: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(bucket) = self.grid.get(&(cx + dx, cy + dy)) {
                    for &idx in bucket {
                        let np = self.nodes[idx];
                        let ddx = np.x - p.x;
                        let ddy = np.y - p.y;
                        if ddx * ddx + ddy * ddy < self.tol2 {
                            best = Some(match best {
                                Some(b) => b.min(idx),
                                None => idx,
                            });
                        }
                    }
                }
            }
        }
        if let Some(id) = best {
            return id;
        }
        let id = self.nodes.len();
        self.nodes.push(p);
        self.grid.entry((cx, cy)).or_default().push(id);
        id
    }

    /// Find existing node within a custom tolerance `r` (or insert if none).
    #[inline]
    pub fn get_or_insert_with_tol(&mut self, p: Point2, r: f64) -> usize {
        let r2 = r * r;
        let span = ((r / self.tol).ceil() as i64).max(1);
        let (cx, cy) = self.cell_of(p);
        let mut best: Option<usize> = None;
        for dx in -span..=span {
            for dy in -span..=span {
                if let Some(bucket) = self.grid.get(&(cx + dx, cy + dy)) {
                    for &idx in bucket {
                        let np = self.nodes[idx];
                        let ddx = np.x - p.x;
                        let ddy = np.y - p.y;
                        if ddx * ddx + ddy * ddy < r2 {
                            best = Some(match best {
                                Some(b) => b.min(idx),
                                None => idx,
                            });
                        }
                    }
                }
            }
        }
        if let Some(id) = best {
            return id;
        }
        let id = self.nodes.len();
        self.nodes.push(p);
        self.grid.entry((cx, cy)).or_default().push(id);
        id
    }

    pub fn into_nodes(self) -> Vec<Point2> {
        self.nodes
    }
}
