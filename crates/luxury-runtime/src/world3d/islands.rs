//! Disjoint-set (Union-Find) physics island partitioning for parallel PGS solving.
//!
//! Static and kinematic bodies (`inv_mass == 0`) never act as island bridges,
//! allowing hundreds of resting/moving stacks around an open world to solve in
//! parallel across all CPU worker lanes without data races.

use super::collision::ContactManifold;
use std::collections::HashMap;

/// Independent connected component of dynamic bodies and their contact manifolds.
#[derive(Debug, Clone)]
pub struct PhysicsIsland {
    pub dynamic_indices: Vec<usize>,
    pub manifold_indices: Vec<usize>,
}

struct UnionFind {
    parent: Vec<usize>,
    rank: Vec<u8>,
}

impl UnionFind {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
            rank: vec![0; len],
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let p = self.parent[x];
            self.parent[x] = self.parent[p];
            x = p;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return;
        }
        if self.rank[ra] < self.rank[rb] {
            self.parent[ra] = rb;
        } else if self.rank[ra] > self.rank[rb] {
            self.parent[rb] = ra;
        } else {
            self.parent[rb] = ra;
            self.rank[ra] = self.rank[ra].saturating_add(1);
        }
    }
}

/// Partitions active contact manifolds into independent dynamic [`PhysicsIsland`]s.
/// Static bodies never bridge two separate dynamic islands.
pub fn build_contact_islands(
    body_count: usize,
    is_dynamic_active: &[bool],
    manifolds: &[ContactManifold],
) -> Vec<PhysicsIsland> {
    if manifolds.is_empty() || body_count == 0 {
        return Vec::new();
    }
    let mut uf = UnionFind::new(body_count);
    for m in manifolds {
        if m.point_count == 0 {
            continue;
        }
        if is_dynamic_active[m.idx_a] && is_dynamic_active[m.idx_b] {
            uf.union(m.idx_a, m.idx_b);
        }
    }

    let mut islands_by_root: HashMap<usize, PhysicsIsland> = HashMap::new();
    let mut roots_order: Vec<usize> = Vec::new();

    for (m_idx, m) in manifolds.iter().enumerate() {
        if m.point_count == 0 {
            continue;
        }
        let dyn_anchor = if is_dynamic_active[m.idx_a] {
            Some(m.idx_a)
        } else if is_dynamic_active[m.idx_b] {
            Some(m.idx_b)
        } else {
            None
        };
        let Some(anchor) = dyn_anchor else {
            continue;
        };
        let root = uf.find(anchor);
        let entry = islands_by_root.entry(root).or_insert_with(|| {
            roots_order.push(root);
            PhysicsIsland {
                dynamic_indices: Vec::new(),
                manifold_indices: Vec::new(),
            }
        });
        entry.manifold_indices.push(m_idx);
        if is_dynamic_active[m.idx_a] {
            entry.dynamic_indices.push(m.idx_a);
        }
        if is_dynamic_active[m.idx_b] {
            entry.dynamic_indices.push(m.idx_b);
        }
    }

    let mut out = Vec::with_capacity(roots_order.len());
    for root in roots_order {
        let mut island = islands_by_root.remove(&root).expect("recorded island root");
        island.dynamic_indices.sort_unstable();
        island.dynamic_indices.dedup();
        out.push(island);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Vec3, world3d::materials::PairMaterial};

    #[test]
    fn static_floor_does_not_merge_separate_dynamic_stacks() {
        // body 0 = static floor; bodies 1,2 = stack A; bodies 3,4 = stack B.
        let is_dyn = [false, true, true, true, true];
        let mat = PairMaterial {
            static_friction: 0.5,
            kinetic_friction: 0.4,
            restitution: 0.0,
            restitution_threshold: 1.0,
        };
        let mut m0 = ContactManifold::empty(1, 0, Vec3::Y, mat);
        m0.point_count = 1;
        let mut m1 = ContactManifold::empty(2, 1, Vec3::Y, mat);
        m1.point_count = 1;
        let mut m2 = ContactManifold::empty(3, 0, Vec3::Y, mat);
        m2.point_count = 1;
        let mut m3 = ContactManifold::empty(4, 3, Vec3::Y, mat);
        m3.point_count = 1;

        let islands = build_contact_islands(5, &is_dyn, &[m0, m1, m2, m3]);
        assert_eq!(islands.len(), 2);
        assert_eq!(islands[0].dynamic_indices, vec![1, 2]);
        assert_eq!(islands[1].dynamic_indices, vec![3, 4]);
    }
}
