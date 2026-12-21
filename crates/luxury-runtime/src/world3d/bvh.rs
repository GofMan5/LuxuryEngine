//! Dynamic SAH AABB tree (`DynamicBvh`) and collision layer bitmasks
//! (`CollisionFilter`) for O(N log N) 3D broadphase, raycast, and spatial queries.

use super::body::Aabb3;

pub const FAT_AABB_MARGIN: f32 = 0.08;

/// Standard collision layer bitflags for world/character/projectile/vehicle filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollisionFilter {
    pub layer: u32,
    pub mask: u32,
}

impl CollisionFilter {
    pub const LAYER_WORLD: u32 = 1 << 0;
    pub const LAYER_PLAYER: u32 = 1 << 1;
    pub const LAYER_DYNAMIC: u32 = 1 << 2;
    pub const LAYER_VEHICLE: u32 = 1 << 3;
    pub const LAYER_PROJECTILE: u32 = 1 << 4;
    pub const LAYER_DEBRIS: u32 = 1 << 5;

    pub const ALL: Self = Self {
        layer: Self::LAYER_WORLD,
        mask: u32::MAX,
    };

    #[inline]
    pub const fn interacts(self, other: Self) -> bool {
        (self.layer & other.mask) != 0 && (other.layer & self.mask) != 0
    }
}

impl Default for CollisionFilter {
    fn default() -> Self {
        Self::ALL
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BvhNode {
    aabb: Aabb3,
    parent: Option<u32>,
    left: Option<u32>,
    right: Option<u32>,
    user_data: Option<u32>,
    height: i32,
    next_free: Option<u32>,
}

/// Self-balancing Surface-Area-Heuristic (SAH) Dynamic AABB tree backed by
/// contiguous slot indices (zero pointers, `unsafe_code = "forbid"`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DynamicBvh {
    nodes: Vec<BvhNode>,
    root: Option<u32>,
    free_head: Option<u32>,
    leaf_count: usize,
}

impl DynamicBvh {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.root = None;
        self.free_head = None;
        self.leaf_count = 0;
    }

    pub fn leaf_count(&self) -> usize {
        self.leaf_count
    }

    /// Inserts a leaf node wrapping `tight_aabb` inflated by `FAT_AABB_MARGIN`.
    pub fn insert(&mut self, user_data: u32, tight_aabb: Aabb3) -> u32 {
        let leaf_idx = self.alloc_node();
        self.nodes[leaf_idx as usize] = BvhNode {
            aabb: tight_aabb.inflated(FAT_AABB_MARGIN),
            parent: None,
            left: None,
            right: None,
            user_data: Some(user_data),
            height: 0,
            next_free: None,
        };
        self.insert_leaf(leaf_idx);
        self.leaf_count += 1;
        leaf_idx
    }

    /// Updates a leaf's tight AABB. Returns `true` if it escaped its fat AABB and
    /// triggered a tree re-insertion, or `false` when handled in O(1).
    pub fn update(&mut self, leaf_idx: u32, tight_aabb: Aabb3, disp: [f32; 3]) -> bool {
        let current = self.nodes[leaf_idx as usize].aabb;
        if aabb_contains(&current, &tight_aabb) {
            return false;
        }
        self.remove_leaf(leaf_idx);
        let mut fat = tight_aabb.inflated(FAT_AABB_MARGIN);
        // Speculatively expand in motion direction to minimize future re-insertions.
        for (axis, &d_val) in disp.iter().enumerate() {
            let d = (d_val * 6.0).clamp(-0.6, 0.6);
            if d < 0.0 {
                fat.min[axis] += d;
            } else {
                fat.max[axis] += d;
            }
        }
        self.nodes[leaf_idx as usize].aabb = fat;
        self.insert_leaf(leaf_idx);
        true
    }

    /// Returns `true` when `tight_aabb` is already completely enclosed by `leaf_idx`'s fat AABB.
    #[inline]
    pub fn contains_leaf(&self, leaf_idx: u32, tight_aabb: &Aabb3) -> bool {
        self.nodes
            .get(leaf_idx as usize)
            .is_some_and(|n| aabb_contains(&n.aabb, tight_aabb))
    }

    /// Removes `leaf_idx` from the tree and recycles its internal slot.
    pub fn remove(&mut self, leaf_idx: u32) {
        self.remove_leaf(leaf_idx);
        self.free_node(leaf_idx);
        self.leaf_count = self.leaf_count.saturating_sub(1);
    }

    /// Rebuilds the tree from `(user_data, tight_aabb)` slices using top-down SAH/median splits.
    pub fn rebuild_from_slices(&mut self, items: &[(u32, Aabb3)]) {
        let mut entries: Vec<(u32, Aabb3)> = items.to_vec();
        self.rebuild_from_entries_mut(&mut entries);
    }

    /// Rebuilds the tree in place from a caller-owned scratch slice (zero heap allocations).
    pub fn rebuild_from_entries_mut(&mut self, entries: &mut [(u32, Aabb3)]) {
        self.clear();
        if entries.is_empty() {
            return;
        }
        self.nodes.reserve(entries.len() * 2);
        self.root = Some(self.build_recursive(entries, None, None));
        self.leaf_count = entries.len();
    }

    /// Rebuilds the tree in place and records each `user_data`'s leaf slot into
    /// `leaf_by_idx` (entries absent from `entries` are set to `u32::MAX`).
    pub fn rebuild_from_entries_with_leaves(
        &mut self,
        entries: &mut [(u32, Aabb3)],
        leaf_by_idx: &mut [u32],
    ) {
        leaf_by_idx.fill(u32::MAX);
        self.clear();
        if entries.is_empty() {
            return;
        }
        self.nodes.reserve(entries.len() * 2);
        self.root = Some(self.build_recursive(entries, None, Some(leaf_by_idx)));
        self.leaf_count = entries.len();
    }

    fn build_recursive(
        &mut self,
        items: &mut [(u32, Aabb3)],
        parent: Option<u32>,
        mut leaf_by_idx: Option<&mut [u32]>,
    ) -> u32 {
        debug_assert!(!items.is_empty());
        if items.len() == 1 {
            let (user_data, aabb) = items[0];
            let idx = self.alloc_node();
            self.nodes[idx as usize] = BvhNode {
                aabb: aabb.inflated(FAT_AABB_MARGIN),
                parent,
                left: None,
                right: None,
                user_data: Some(user_data),
                height: 0,
                next_free: None,
            };
            if let Some(table) = leaf_by_idx.as_deref_mut()
                && let Some(slot) = table.get_mut(user_data as usize)
            {
                *slot = idx;
            }
            return idx;
        }
        let mut bounds = items[0].1;
        for (_, box_i) in &items[1..] {
            bounds = aabb_union(&bounds, box_i);
        }
        let ext = [
            bounds.max[0] - bounds.min[0],
            bounds.max[1] - bounds.min[1],
            bounds.max[2] - bounds.min[2],
        ];
        let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
            0
        } else if ext[1] >= ext[2] {
            1
        } else {
            2
        };
        let mid = items.len() / 2;
        items.select_nth_unstable_by(mid, |a, b| {
            let ca = a.1.min[axis] + a.1.max[axis];
            let cb = b.1.min[axis] + b.1.max[axis];
            ca.total_cmp(&cb)
        });
        let node_idx = self.alloc_node();
        self.nodes[node_idx as usize] = BvhNode {
            aabb: bounds.inflated(FAT_AABB_MARGIN),
            parent,
            left: None,
            right: None,
            user_data: None,
            height: 0,
            next_free: None,
        };
        let (left_slice, right_slice) = items.split_at_mut(mid);
        let left = self.build_recursive(left_slice, Some(node_idx), leaf_by_idx.as_deref_mut());
        let right = self.build_recursive(right_slice, Some(node_idx), leaf_by_idx);
        let lh = self.nodes[left as usize].height;
        let rh = self.nodes[right as usize].height;
        let combined = aabb_union(
            &self.nodes[left as usize].aabb,
            &self.nodes[right as usize].aabb,
        );
        self.nodes[node_idx as usize].left = Some(left);
        self.nodes[node_idx as usize].right = Some(right);
        self.nodes[node_idx as usize].height = 1 + lh.max(rh);
        self.nodes[node_idx as usize].aabb = combined;
        node_idx
    }

    /// Collects all `user_data` whose AABBs overlap `region` (inclusive boundary).
    pub fn query_aabb(&self, region: &Aabb3, out: &mut Vec<u32>) {
        out.clear();
        let Some(root) = self.root else {
            return;
        };
        let nodes = self.nodes.as_slice();
        let rmin = region.min;
        let rmax = region.max;
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = root;
        while sp > 0 {
            sp -= 1;
            let idx = stack[sp];
            let node = &nodes[idx as usize];
            let na = &node.aabb;
            if na.min[0] > rmax[0]
                || na.max[0] < rmin[0]
                || na.min[1] > rmax[1]
                || na.max[1] < rmin[1]
                || na.min[2] > rmax[2]
                || na.max[2] < rmin[2]
            {
                continue;
            }
            if let Some(user_data) = node.user_data {
                out.push(user_data);
            } else {
                if let Some(left) = node.left
                    && sp < stack.len()
                {
                    stack[sp] = left;
                    sp += 1;
                }
                if let Some(right) = node.right
                    && sp < stack.len()
                {
                    stack[sp] = right;
                    sp += 1;
                }
            }
        }
    }

    /// Collects all `user_data` intersected by ray `(origin, unit_dir, max_distance)`.
    pub fn query_ray(
        &self,
        origin: [f32; 3],
        unit_dir: [f32; 3],
        max_distance: f32,
        out: &mut Vec<u32>,
    ) {
        out.clear();
        let Some(root) = self.root else {
            return;
        };
        let inv_dir = [
            if unit_dir[0].abs() >= 1e-8 {
                1.0 / unit_dir[0]
            } else {
                f32::INFINITY
            },
            if unit_dir[1].abs() >= 1e-8 {
                1.0 / unit_dir[1]
            } else {
                f32::INFINITY
            },
            if unit_dir[2].abs() >= 1e-8 {
                1.0 / unit_dir[2]
            } else {
                f32::INFINITY
            },
        ];
        let mut stack = [0u32; 128];
        let mut sp = 1usize;
        stack[0] = root;
        let mut overflow: Option<Vec<u32>> = None;
        while sp > 0 || overflow.as_ref().is_some_and(|v| !v.is_empty()) {
            let idx = if let Some(ov) = overflow.as_mut()
                && !ov.is_empty()
            {
                ov.pop().unwrap_or(root)
            } else {
                sp -= 1;
                stack[sp]
            };
            let node = &self.nodes[idx as usize];
            if !ray_hits_aabb(origin, unit_dir, inv_dir, max_distance, &node.aabb) {
                continue;
            }
            if let Some(user_data) = node.user_data {
                out.push(user_data);
            } else {
                for child in [node.left, node.right].into_iter().flatten() {
                    if sp < stack.len() {
                        stack[sp] = child;
                        sp += 1;
                    } else {
                        overflow.get_or_insert_with(Vec::new).push(child);
                    }
                }
            }
        }
    }

    fn alloc_node(&mut self) -> u32 {
        if let Some(idx) = self.free_head {
            self.free_head = self.nodes[idx as usize].next_free;
            return idx;
        }
        let idx = self.nodes.len() as u32;
        self.nodes.push(BvhNode {
            aabb: Aabb3 {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            parent: None,
            left: None,
            right: None,
            user_data: None,
            height: -1,
            next_free: None,
        });
        idx
    }

    fn free_node(&mut self, idx: u32) {
        self.nodes[idx as usize].parent = None;
        self.nodes[idx as usize].left = None;
        self.nodes[idx as usize].right = None;
        self.nodes[idx as usize].user_data = None;
        self.nodes[idx as usize].height = -1;
        self.nodes[idx as usize].next_free = self.free_head;
        self.free_head = Some(idx);
    }

    fn insert_leaf(&mut self, leaf: u32) {
        let Some(mut index) = self.root else {
            self.root = Some(leaf);
            self.nodes[leaf as usize].parent = None;
            return;
        };
        let leaf_aabb = self.nodes[leaf as usize].aabb;

        while self.nodes[index as usize].user_data.is_none() {
            let left = self.nodes[index as usize].left.expect("internal left");
            let right = self.nodes[index as usize].right.expect("internal right");
            let area = aabb_surface_area(&self.nodes[index as usize].aabb);
            let combined_aabb = aabb_union(&self.nodes[index as usize].aabb, &leaf_aabb);
            let combined_area = aabb_surface_area(&combined_aabb);

            let cost = 2.0 * combined_area;
            let inheritance_cost = 2.0 * (combined_area - area);

            let cost_child = |child: u32| -> f32 {
                let ca = &self.nodes[child as usize].aabb;
                let u = aabb_surface_area(&aabb_union(&leaf_aabb, ca));
                if self.nodes[child as usize].user_data.is_some() {
                    u + inheritance_cost
                } else {
                    (u - aabb_surface_area(ca)) + inheritance_cost
                }
            };
            let cost_left = cost_child(left);
            let cost_right = cost_child(right);
            if cost < cost_left && cost < cost_right {
                break;
            }
            index = if cost_left < cost_right { left } else { right };
        }

        let old_parent = self.nodes[index as usize].parent;
        let new_parent = self.alloc_node();
        self.nodes[new_parent as usize] = BvhNode {
            aabb: aabb_union(&leaf_aabb, &self.nodes[index as usize].aabb),
            parent: old_parent,
            left: Some(index),
            right: Some(leaf),
            user_data: None,
            height: self.nodes[index as usize].height + 1,
            next_free: None,
        };
        self.nodes[index as usize].parent = Some(new_parent);
        self.nodes[leaf as usize].parent = Some(new_parent);

        if let Some(op) = old_parent {
            if self.nodes[op as usize].left == Some(index) {
                self.nodes[op as usize].left = Some(new_parent);
            } else {
                self.nodes[op as usize].right = Some(new_parent);
            }
        } else {
            self.root = Some(new_parent);
        }

        self.walk_up_refit_and_balance(Some(new_parent));
    }

    fn remove_leaf(&mut self, leaf: u32) {
        if self.root == Some(leaf) {
            self.root = None;
            return;
        }
        let parent = self.nodes[leaf as usize].parent.expect("leaf has parent");
        let grand_parent = self.nodes[parent as usize].parent;
        let sibling = if self.nodes[parent as usize].left == Some(leaf) {
            self.nodes[parent as usize].right.expect("sibling")
        } else {
            self.nodes[parent as usize].left.expect("sibling")
        };

        if let Some(gp) = grand_parent {
            if self.nodes[gp as usize].left == Some(parent) {
                self.nodes[gp as usize].left = Some(sibling);
            } else {
                self.nodes[gp as usize].right = Some(sibling);
            }
            self.nodes[sibling as usize].parent = Some(gp);
            self.free_node(parent);
            self.walk_up_refit_and_balance(Some(gp));
        } else {
            self.root = Some(sibling);
            self.nodes[sibling as usize].parent = None;
            self.free_node(parent);
        }
    }

    fn walk_up_refit_and_balance(&mut self, mut curr: Option<u32>) {
        while let Some(idx) = curr {
            let balanced = self.balance(idx);
            let left = self.nodes[balanced as usize].left.expect("left");
            let right = self.nodes[balanced as usize].right.expect("right");
            self.nodes[balanced as usize].height = 1 + self.nodes[left as usize]
                .height
                .max(self.nodes[right as usize].height);
            self.nodes[balanced as usize].aabb = aabb_union(
                &self.nodes[left as usize].aabb,
                &self.nodes[right as usize].aabb,
            );
            curr = self.nodes[balanced as usize].parent;
        }
    }

    fn balance(&mut self, i_a: u32) -> u32 {
        if self.nodes[i_a as usize].user_data.is_some() || self.nodes[i_a as usize].height < 2 {
            return i_a;
        }
        let i_b = self.nodes[i_a as usize].left.expect("left");
        let i_c = self.nodes[i_a as usize].right.expect("right");
        let balance = self.nodes[i_c as usize].height - self.nodes[i_b as usize].height;

        if balance > 1 {
            let i_f = self.nodes[i_c as usize].left.expect("f");
            let i_g = self.nodes[i_c as usize].right.expect("g");
            self.nodes[i_c as usize].left = Some(i_a);
            self.nodes[i_c as usize].parent = self.nodes[i_a as usize].parent;
            self.nodes[i_a as usize].parent = Some(i_c);
            if let Some(p) = self.nodes[i_c as usize].parent {
                if self.nodes[p as usize].left == Some(i_a) {
                    self.nodes[p as usize].left = Some(i_c);
                } else {
                    self.nodes[p as usize].right = Some(i_c);
                }
            } else {
                self.root = Some(i_c);
            }
            if self.nodes[i_f as usize].height > self.nodes[i_g as usize].height {
                self.nodes[i_c as usize].right = Some(i_f);
                self.nodes[i_a as usize].right = Some(i_g);
                self.nodes[i_g as usize].parent = Some(i_a);
                self.refit_internal(i_a, i_b, i_g);
                self.refit_internal(i_c, i_a, i_f);
            } else {
                self.nodes[i_c as usize].right = Some(i_g);
                self.nodes[i_a as usize].right = Some(i_f);
                self.nodes[i_f as usize].parent = Some(i_a);
                self.refit_internal(i_a, i_b, i_f);
                self.refit_internal(i_c, i_a, i_g);
            }
            return i_c;
        }
        if balance < -1 {
            let i_d = self.nodes[i_b as usize].left.expect("d");
            let i_e = self.nodes[i_b as usize].right.expect("e");
            self.nodes[i_b as usize].left = Some(i_a);
            self.nodes[i_b as usize].parent = self.nodes[i_a as usize].parent;
            self.nodes[i_a as usize].parent = Some(i_b);
            if let Some(p) = self.nodes[i_b as usize].parent {
                if self.nodes[p as usize].left == Some(i_a) {
                    self.nodes[p as usize].left = Some(i_b);
                } else {
                    self.nodes[p as usize].right = Some(i_b);
                }
            } else {
                self.root = Some(i_b);
            }
            if self.nodes[i_d as usize].height > self.nodes[i_e as usize].height {
                self.nodes[i_b as usize].right = Some(i_d);
                self.nodes[i_a as usize].left = Some(i_e);
                self.nodes[i_e as usize].parent = Some(i_a);
                self.refit_internal(i_a, i_e, i_c);
                self.refit_internal(i_b, i_a, i_d);
            } else {
                self.nodes[i_b as usize].right = Some(i_e);
                self.nodes[i_a as usize].left = Some(i_d);
                self.nodes[i_d as usize].parent = Some(i_a);
                self.refit_internal(i_a, i_d, i_c);
                self.refit_internal(i_b, i_a, i_e);
            }
            return i_b;
        }
        i_a
    }

    fn refit_internal(&mut self, parent: u32, left: u32, right: u32) {
        self.nodes[parent as usize].aabb = aabb_union(
            &self.nodes[left as usize].aabb,
            &self.nodes[right as usize].aabb,
        );
        self.nodes[parent as usize].height = 1 + self.nodes[left as usize]
            .height
            .max(self.nodes[right as usize].height);
    }
}

#[inline]
fn aabb_union(a: &Aabb3, b: &Aabb3) -> Aabb3 {
    Aabb3 {
        min: [
            a.min[0].min(b.min[0]),
            a.min[1].min(b.min[1]),
            a.min[2].min(b.min[2]),
        ],
        max: [
            a.max[0].max(b.max[0]),
            a.max[1].max(b.max[1]),
            a.max[2].max(b.max[2]),
        ],
    }
}

#[inline]
fn aabb_contains(outer: &Aabb3, inner: &Aabb3) -> bool {
    (0..3).all(|k| outer.min[k] <= inner.min[k] && outer.max[k] >= inner.max[k])
}

#[inline]
fn aabb_surface_area(a: &Aabb3) -> f32 {
    let dx = (a.max[0] - a.min[0]).max(0.0);
    let dy = (a.max[1] - a.min[1]).max(0.0);
    let dz = (a.max[2] - a.min[2]).max(0.0);
    2.0 * (dx * dy + dy * dz + dz * dx)
}

#[inline]
fn ray_hits_aabb(
    origin: [f32; 3],
    dir: [f32; 3],
    inv_dir: [f32; 3],
    max_dist: f32,
    aabb: &Aabb3,
) -> bool {
    let mut tmin = 0.0_f32;
    let mut tmax = max_dist;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-8 {
            if origin[axis] < aabb.min[axis] || origin[axis] > aabb.max[axis] {
                return false;
            }
            continue;
        }
        let t1 = (aabb.min[axis] - origin[axis]) * inv_dir[axis];
        let t2 = (aabb.max[axis] - origin[axis]) * inv_dir[axis];
        let (lo, hi) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
        tmin = tmin.max(lo);
        tmax = tmax.min(hi);
        if tmin > tmax {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_bvh_handles_10000_aabbs_and_incremental_updates() {
        let mut items = Vec::with_capacity(10_000);
        for i in 0..10_000u32 {
            let x = (i % 100) as f32 * 4.0;
            let z = (i / 100) as f32 * 4.0;
            items.push((i, Aabb3::centered([x, 0.5, z], [0.5, 0.5, 0.5])));
        }
        let mut bvh = DynamicBvh::new();
        bvh.rebuild_from_slices(&items);
        assert_eq!(bvh.leaf_count(), 10_000);

        let mut hits = Vec::new();
        bvh.query_aabb(
            &Aabb3::centered([16.0, 0.5, 16.0], [1.0, 1.0, 1.0]),
            &mut hits,
        );
        assert_eq!(hits, vec![404]);

        bvh.query_ray([0.0, 0.5, -2.0], [0.0, 0.0, 1.0], 50.0, &mut hits);
        assert!(hits.contains(&0));
        assert!(hits.contains(&100));

        // Incremental insert/update/remove roundtrip.
        let extra = bvh.insert(
            99_999,
            Aabb3::centered([500.0, 2.0, 500.0], [1.0, 1.0, 1.0]),
        );
        assert!(!bvh.update(
            extra,
            Aabb3::centered([500.02, 2.0, 500.0], [1.0, 1.0, 1.0]),
            [0.02, 0.0, 0.0]
        ));
        assert!(bvh.update(
            extra,
            Aabb3::centered([520.0, 2.0, 500.0], [1.0, 1.0, 1.0]),
            [20.0, 0.0, 0.0]
        ));
        bvh.query_aabb(
            &Aabb3::centered([520.0, 2.0, 500.0], [0.5, 0.5, 0.5]),
            &mut hits,
        );
        assert_eq!(hits, vec![99_999]);
        bvh.remove(extra);
        bvh.query_aabb(
            &Aabb3::centered([520.0, 2.0, 500.0], [0.5, 0.5, 0.5]),
            &mut hits,
        );
        assert!(hits.is_empty());
    }
}
