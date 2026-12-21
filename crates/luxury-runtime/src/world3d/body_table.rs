//! Dense contiguous body storage (`Vec<(Uuid, Body3D)>`) paired with an `O(1)`
//! `Uuid -> usize` index map for cache-friendly, zero-copy physics stepping.

use super::body::Body3D;
use luxury_scene::Uuid;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub(crate) struct BodyTable {
    entries: Vec<(Uuid, Body3D)>,
    index_by_id: HashMap<Uuid, usize>,
}

impl PartialEq for BodyTable {
    fn eq(&self, other: &Self) -> bool {
        if self.entries.len() != other.entries.len() {
            return false;
        }
        self.entries
            .iter()
            .all(|(id, body)| other.get(id).is_some_and(|rhs| rhs == body))
    }
}

impl BodyTable {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub(super) fn contains_key(&self, id: &Uuid) -> bool {
        self.index_by_id.contains_key(id)
    }

    #[inline]
    pub(super) fn get(&self, id: &Uuid) -> Option<&Body3D> {
        let &idx = self.index_by_id.get(id)?;
        self.entries.get(idx).map(|(_, b)| b)
    }

    #[inline]
    pub(super) fn get_mut(&mut self, id: &Uuid) -> Option<&mut Body3D> {
        let &idx = self.index_by_id.get(id)?;
        self.entries.get_mut(idx).map(|(_, b)| b)
    }

    #[inline]
    pub(super) fn get_by_index(&self, idx: usize) -> Option<(Uuid, &Body3D)> {
        self.entries.get(idx).map(|(id, b)| (*id, b))
    }

    #[inline]
    pub(super) fn entries_mut(&mut self) -> &mut Vec<(Uuid, Body3D)> {
        &mut self.entries
    }

    pub(super) fn insert(&mut self, id: Uuid, body: Body3D) -> Option<Body3D> {
        if let Some(&idx) = self.index_by_id.get(&id) {
            let old = std::mem::replace(&mut self.entries[idx].1, body);
            return Some(old);
        }
        let idx = self.entries.len();
        self.entries.push((id, body));
        self.index_by_id.insert(id, idx);
        None
    }

    pub(super) fn remove(&mut self, id: &Uuid) -> Option<Body3D> {
        let idx = self.index_by_id.remove(id)?;
        let (_, removed) = self.entries.swap_remove(idx);
        if let Some((moved_id, _)) = self.entries.get(idx) {
            self.index_by_id.insert(*moved_id, idx);
        }
        Some(removed)
    }

    #[inline]
    pub(super) fn iter(&self) -> impl Iterator<Item = (&Uuid, &Body3D)> + '_ {
        self.entries.iter().map(|(id, b)| (id, b))
    }

    #[inline]
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut Body3D> + '_ {
        self.entries.iter_mut().map(|(_, b)| b)
    }
}

impl<'a> IntoIterator for &'a BodyTable {
    type Item = (&'a Uuid, &'a Body3D);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (Uuid, Body3D)>,
        fn(&'a (Uuid, Body3D)) -> (&'a Uuid, &'a Body3D),
    >;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter().map(|(id, b)| (id, b))
    }
}
