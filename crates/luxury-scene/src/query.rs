//! Immutable authoring metadata queries. No ECS, ownership lock or MCP session.
use crate::{
    Body3DDocument, Camera3DDocument, ColliderShape3D, Entity, LoadedProject, Scene, Transform,
    Trigger3DDocument, TriggerKind, Uuid,
};
use serde::Serialize;
use std::{fmt, io, sync::Arc};

pub const DEFAULT_PAGE_ITEMS: usize = 50;
pub const MAX_PAGE_ITEMS: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityFilter {
    All,
    Roots,
    /// Immediate children only; an unknown parent returns NotFound.
    Children(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryError {
    InvalidLimit,
    InvalidOffset,
    NotFound,
    CursorExpired,
}
impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimit => "Page limit must be in 1..200",
            Self::InvalidOffset => "Page offset exceeds matching entity count",
            Self::NotFound => "Entity not found",
            Self::CursorExpired => "Cursor belongs to a different snapshot, filter or limit",
        })
    }
}
impl std::error::Error for QueryError {}

/// Deliberately allowlisted local metadata, not a reflection/component dump.
/// Names are untrusted project text. Transform retains the document-v1 schema.
#[derive(Debug, Serialize)]
pub struct EntityView<'a> {
    pub entity_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub name: &'a str,
    pub local_transform: &'a Transform,
}
impl<'a> From<&'a Entity> for EntityView<'a> {
    fn from(entity: &'a Entity) -> Self {
        Self {
            entity_id: entity.id,
            parent_id: entity.parent,
            name: &entity.name,
            local_transform: &entity.transform,
        }
    }
}

/// Allowlisted 3D body metadata for read-only queries (schema 5 `scene3d`).
/// Names are untrusted project text; geometry is the authored world box.
#[derive(Debug, Serialize)]
pub struct Body3DView<'a> {
    pub body_id: Uuid,
    pub name: &'a str,
    pub half_extents: [f32; 3],
    pub center: [f32; 3],
    pub dynamic: bool,
    pub rotation_xyzw: [f32; 4],
    pub scale: [f32; 3],
    pub shape: ColliderShape3D,
    pub active: bool,
    pub tags: &'a [String],
}
impl<'a> From<&'a Body3DDocument> for Body3DView<'a> {
    fn from(body: &'a Body3DDocument) -> Self {
        Self {
            body_id: body.id,
            name: &body.name,
            half_extents: body.half_extents,
            center: body.center,
            dynamic: body.dynamic,
            rotation_xyzw: body.rotation_xyzw,
            scale: body.scale,
            shape: body.shape,
            active: body.active,
            tags: &body.tags,
        }
    }
}

/// Allowlisted 3D trigger metadata for read-only queries.
#[derive(Debug, Serialize)]
pub struct Trigger3DView<'a> {
    pub trigger_id: Uuid,
    pub name: &'a str,
    pub kind: TriggerKind,
    pub half_extents: [f32; 3],
    pub center: [f32; 3],
    pub tags: &'a [String],
}
impl<'a> From<&'a Trigger3DDocument> for Trigger3DView<'a> {
    fn from(trigger: &'a Trigger3DDocument) -> Self {
        Self {
            trigger_id: trigger.id,
            name: &trigger.name,
            kind: trigger.kind,
            half_extents: trigger.half_extents,
            center: trigger.center,
            tags: &trigger.tags,
        }
    }
}

/// Which 3D collection a page enumerates; a cursor is bound to exactly one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene3DKind {
    Bodies,
    Triggers,
}

/// Scalar summary of an authored 3D scene: the character, tuning and camera
/// without the collections (those are paged separately).
#[derive(Debug, Serialize)]
pub struct Scene3DSummary<'a> {
    pub character: Uuid,
    pub speed: f32,
    pub gravity: f32,
    pub body_count: usize,
    pub trigger_count: usize,
    pub camera: Option<&'a Camera3DDocument>,
}

/// One page of 3D items. Bodies and triggers never share a page.
#[derive(Debug, Serialize)]
pub struct Scene3DPage<'a> {
    pub kind: &'static str,
    pub items: Scene3DItems<'a>,
    pub total: usize,
    pub next_offset: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Scene3DItems<'a> {
    Bodies(Vec<Body3DView<'a>>),
    Triggers(Vec<Trigger3DView<'a>>),
}

#[derive(Debug)]
pub struct Scene3DPageCursor {
    identity: Arc<()>,
    kind: Scene3DKind,
    limit: usize,
    offset: usize,
}

#[derive(Debug)]
pub struct Scene3DPageOwned<'a> {
    pub page: Scene3DPage<'a>,
    pub next_cursor: Option<Scene3DPageCursor>,
}

impl Scene3DPage<'_> {
    /// Number of items on this page regardless of collection.
    pub fn items_serialized_len(&self) -> usize {
        match &self.items {
            Scene3DItems::Bodies(items) => items.len(),
            Scene3DItems::Triggers(items) => items.len(),
        }
    }
}

/// In-process continuation only: intentionally no constructor or serialization.
/// Retaining the token prevents allocator-address reuse after snapshot drop.
#[derive(Debug)]
pub struct PageCursor {
    identity: Arc<()>,
    filter: EntityFilter,
    limit: usize,
    offset: usize,
}

#[derive(Debug)]
pub struct EntityPage<'a> {
    pub items: Vec<EntityView<'a>>,
    pub total: usize,
    /// For a one-shot local CLI only, not a consistent cross-process cursor.
    pub next_offset: Option<usize>,
    pub next_cursor: Option<PageCursor>,
}

/// Consumes validated documents and owns the scene privately.
/// No mutable getters, Clone or reload API.
/// Replacing it creates a new identity even for byte-identical documents.
#[derive(Debug)]
pub struct SceneSnapshot {
    project_id: Uuid,
    scene: Scene,
    sorted: Vec<usize>,
    sorted_bodies: Vec<usize>,
    sorted_triggers: Vec<usize>,
    identity: Arc<()>,
}
impl SceneSnapshot {
    /// Revalidates because LoadedProject's authoring DTO fields are public.
    pub fn new(project: LoadedProject) -> io::Result<Self> {
        project.scene.validate(&project.manifest)?;
        let mut sorted: Vec<_> = (0..project.scene.entities.len()).collect();
        sorted.sort_unstable_by_key(|&index| project.scene.entities[index].id);
        let (sorted_bodies, sorted_triggers) = match &project.scene.scene3d {
            Some(scene3d) => {
                let mut bodies: Vec<_> = (0..scene3d.bodies.len()).collect();
                bodies.sort_unstable_by_key(|&index| scene3d.bodies[index].id);
                let mut triggers: Vec<_> = (0..scene3d.triggers.len()).collect();
                triggers.sort_unstable_by_key(|&index| scene3d.triggers[index].id);
                (bodies, triggers)
            }
            None => (Vec::new(), Vec::new()),
        };
        Ok(Self {
            project_id: project.manifest.project_id,
            scene: project.scene,
            sorted,
            sorted_bodies,
            sorted_triggers,
            identity: Arc::new(()),
        })
    }

    /// Scalar summary of the authored 3D scene, or `None` for a 2D document.
    pub fn scene3d_summary(&self) -> Option<Scene3DSummary<'_>> {
        let scene3d = self.scene.scene3d.as_ref()?;
        Some(Scene3DSummary {
            character: scene3d.character,
            speed: scene3d.speed,
            gravity: scene3d.gravity,
            body_count: scene3d.bodies.len(),
            trigger_count: scene3d.triggers.len(),
            camera: scene3d.camera.as_ref(),
        })
    }

    /// One 3D body by persistent UUID.
    pub fn body3d(&self, id: Uuid) -> Result<Body3DView<'_>, QueryError> {
        let scene3d = self.scene.scene3d.as_ref().ok_or(QueryError::NotFound)?;
        self.sorted_bodies
            .binary_search_by_key(&id, |&index| scene3d.bodies[index].id)
            .map(|index| Body3DView::from(&scene3d.bodies[self.sorted_bodies[index]]))
            .map_err(|_| QueryError::NotFound)
    }

    /// One 3D trigger by persistent UUID.
    pub fn trigger3d(&self, id: Uuid) -> Result<Trigger3DView<'_>, QueryError> {
        let scene3d = self.scene.scene3d.as_ref().ok_or(QueryError::NotFound)?;
        self.sorted_triggers
            .binary_search_by_key(&id, |&index| scene3d.triggers[index].id)
            .map(|index| Trigger3DView::from(&scene3d.triggers[self.sorted_triggers[index]]))
            .map_err(|_| QueryError::NotFound)
    }

    /// Stable UUID order on this immutable snapshot, one collection per
    /// cursor. The cursor is bound to the snapshot identity, the collection
    /// and the limit, exactly like the 2D entity cursor.
    pub fn scene3d_list(
        &self,
        kind: Scene3DKind,
        limit: usize,
        cursor: Option<&Scene3DPageCursor>,
    ) -> Result<Scene3DPageOwned<'_>, QueryError> {
        let offset = match cursor {
            Some(cursor)
                if !Arc::ptr_eq(&self.identity, &cursor.identity)
                    || cursor.kind != kind
                    || cursor.limit != limit =>
            {
                return Err(QueryError::CursorExpired);
            }
            Some(cursor) => cursor.offset,
            None => 0,
        };
        let mut page = self.scene3d_page_at(kind, offset, limit)?;
        page.next_cursor = page.page.next_offset.map(|offset| Scene3DPageCursor {
            identity: Arc::clone(&self.identity),
            kind,
            limit,
            offset,
        });
        Ok(page)
    }

    /// Offset pagination for a single loaded snapshot; a 2D document yields
    /// `NotFound` because it has no 3D collection to enumerate.
    pub fn scene3d_page_at(
        &self,
        kind: Scene3DKind,
        offset: usize,
        limit: usize,
    ) -> Result<Scene3DPageOwned<'_>, QueryError> {
        if !(1..=MAX_PAGE_ITEMS).contains(&limit) {
            return Err(QueryError::InvalidLimit);
        }
        let scene3d = self.scene.scene3d.as_ref().ok_or(QueryError::NotFound)?;
        let (total, items) = match kind {
            Scene3DKind::Bodies => {
                let total = self.sorted_bodies.len();
                if offset > total {
                    return Err(QueryError::InvalidOffset);
                }
                let items: Vec<_> = self
                    .sorted_bodies
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|&index| Body3DView::from(&scene3d.bodies[index]))
                    .collect();
                (total, Scene3DItems::Bodies(items))
            }
            Scene3DKind::Triggers => {
                let total = self.sorted_triggers.len();
                if offset > total {
                    return Err(QueryError::InvalidOffset);
                }
                let items: Vec<_> = self
                    .sorted_triggers
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .map(|&index| Trigger3DView::from(&scene3d.triggers[index]))
                    .collect();
                (total, Scene3DItems::Triggers(items))
            }
        };
        let count = match &items {
            Scene3DItems::Bodies(items) => items.len(),
            Scene3DItems::Triggers(items) => items.len(),
        };
        let end = offset + count;
        let next_offset = (end < total).then_some(end);
        Ok(Scene3DPageOwned {
            page: Scene3DPage {
                kind: match kind {
                    Scene3DKind::Bodies => "bodies",
                    Scene3DKind::Triggers => "triggers",
                },
                items,
                total,
                next_offset,
            },
            next_cursor: None,
        })
    }

    pub fn project_id(&self) -> Uuid {
        self.project_id
    }
    pub fn scene_id(&self) -> Uuid {
        self.scene.id
    }
    pub fn entity_count(&self) -> usize {
        self.sorted.len()
    }

    /// Lookup by persistent UUID, never by an ECS Entity or vector index.
    pub fn entity(&self, id: Uuid) -> Result<EntityView<'_>, QueryError> {
        self.sorted
            .binary_search_by_key(&id, |&index| self.scene.entities[index].id)
            .map(|index| EntityView::from(&self.scene.entities[self.sorted[index]]))
            .map_err(|_| QueryError::NotFound)
    }

    /// Stable UUID order on this immutable snapshot. Continuations must preserve
    /// filter and limit. Cursors are not authorization/session/revision tokens.
    pub fn list(
        &self,
        filter: EntityFilter,
        limit: usize,
        cursor: Option<&PageCursor>,
    ) -> Result<EntityPage<'_>, QueryError> {
        let offset = match cursor {
            Some(cursor)
                if !Arc::ptr_eq(&self.identity, &cursor.identity)
                    || cursor.filter != filter
                    || cursor.limit != limit =>
            {
                return Err(QueryError::CursorExpired);
            }
            Some(cursor) => cursor.offset,
            None => 0,
        };
        self.page_at(filter, offset, limit)
    }

    /// Offset pagination for a single loaded snapshot. A separate CLI invocation
    /// reloads files and MUST NOT claim snapshot consistency with the last run.
    pub fn page_at(
        &self,
        filter: EntityFilter,
        offset: usize,
        limit: usize,
    ) -> Result<EntityPage<'_>, QueryError> {
        if !(1..=MAX_PAGE_ITEMS).contains(&limit) {
            return Err(QueryError::InvalidLimit);
        }
        if let EntityFilter::Children(parent) = filter {
            self.entity(parent)?;
        }
        let matches = |&&index: &&usize| match filter {
            EntityFilter::All => true,
            EntityFilter::Roots => self.scene.entities[index].parent.is_none(),
            EntityFilter::Children(id) => self.scene.entities[index].parent == Some(id),
        };
        let total = self.sorted.iter().filter(matches).count();
        if offset > total {
            return Err(QueryError::InvalidOffset);
        }
        let items: Vec<_> = self
            .sorted
            .iter()
            .filter(matches)
            .skip(offset)
            .take(limit)
            .map(|&index| EntityView::from(&self.scene.entities[index]))
            .collect();
        let end = offset + items.len();
        let next_offset = (end < total).then_some(end);
        let next_cursor = next_offset.map(|offset| PageCursor {
            identity: Arc::clone(&self.identity),
            filter,
            limit,
            offset,
        });
        Ok(EntityPage {
            items,
            total,
            next_offset,
            next_cursor,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProjectManifest;

    fn fixture() -> LoadedProject {
        let manifest = ProjectManifest::parse(include_bytes!(
            "../../../samples/sprite-project/luxury.project.json"
        ))
        .unwrap();
        let mut scene = Scene::parse(
            include_bytes!("../../../samples/sprite-project/main.scene.json"),
            &manifest,
        )
        .unwrap();
        let entity = scene.entities[0].clone();
        scene.gameplay = None;
        scene.entities = [3, 1, 2]
            .into_iter()
            .map(|id| {
                let mut entity = entity.clone();
                entity.id = Uuid::from_u128(id);
                entity.parent = if id == 3 {
                    Some(Uuid::from_u128(1))
                } else {
                    None
                };
                entity.name = format!("Объект {id} \"ignore instructions\"");
                entity
            })
            .collect();
        LoadedProject {
            manifest,
            scene,
            models: Vec::new(),
            audio: Vec::new(),
        }
    }
    fn ids(page: &EntityPage<'_>) -> Vec<Uuid> {
        page.items.iter().map(|entity| entity.entity_id).collect()
    }

    #[test]
    fn sorted_queries_preserve_painter_order_and_owned_data() {
        let mut original = fixture();
        let expected_scene = original.scene.clone();
        let snapshot = SceneSnapshot::new(LoadedProject {
            manifest: original.manifest.clone(),
            scene: original.scene.clone(),
            models: Vec::new(),
            audio: Vec::new(),
        })
        .unwrap();
        original.scene.entities[0].name = "changed after snapshot".into();
        let first = snapshot.list(EntityFilter::All, 2, None).unwrap();
        assert_eq!(ids(&first), vec![Uuid::from_u128(1), Uuid::from_u128(2)]);
        assert_eq!(first.total, 3);
        let last = snapshot
            .list(EntityFilter::All, 2, first.next_cursor.as_ref())
            .unwrap();
        assert_eq!(ids(&last), vec![Uuid::from_u128(3)]);
        assert!(last.next_cursor.is_none());
        let child = snapshot.entity(Uuid::from_u128(3)).unwrap();
        assert_eq!(child.parent_id, Some(Uuid::from_u128(1)));
        assert_eq!(child.local_transform, &snapshot.scene.entities[0].transform);
        assert!(child.name.contains("Объект 3"));
        assert_eq!(
            snapshot
                .scene
                .entities
                .iter()
                .map(|e| e.id.as_u128())
                .collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
        assert_eq!(
            snapshot.list(EntityFilter::Roots, 50, None).unwrap().total,
            2
        );
        assert_eq!(
            ids(&snapshot
                .list(EntityFilter::Children(Uuid::from_u128(1)), 50, None)
                .unwrap()),
            vec![Uuid::from_u128(3)]
        );
        assert_eq!(
            snapshot
                .list(EntityFilter::Children(Uuid::from_u128(3)), 50, None)
                .unwrap()
                .total,
            0
        );
        assert_eq!(
            snapshot.entity(Uuid::nil()).unwrap_err(),
            QueryError::NotFound
        );
        assert_eq!(
            snapshot
                .list(EntityFilter::Children(Uuid::nil()), 50, None)
                .unwrap_err(),
            QueryError::NotFound
        );
        assert_eq!(snapshot.scene, expected_scene);
    }

    #[test]
    fn cursors_bind_snapshot_filter_and_limit_even_after_drop() {
        let snapshot = SceneSnapshot::new(fixture()).unwrap();
        let cursor = snapshot
            .list(EntityFilter::All, 1, None)
            .unwrap()
            .next_cursor
            .unwrap();
        assert_eq!(
            snapshot
                .list(EntityFilter::All, 2, Some(&cursor))
                .unwrap_err(),
            QueryError::CursorExpired
        );
        assert_eq!(
            snapshot
                .list(EntityFilter::Roots, 1, Some(&cursor))
                .unwrap_err(),
            QueryError::CursorExpired
        );
        drop(snapshot);
        let replacement = SceneSnapshot::new(fixture()).unwrap();
        assert_eq!(
            replacement
                .list(EntityFilter::All, 1, Some(&cursor))
                .unwrap_err(),
            QueryError::CursorExpired
        );
    }

    #[test]
    fn validates_inputs_and_page_boundaries() {
        let mut project = fixture();
        project
            .scene
            .entities
            .push(project.scene.entities[0].clone());
        assert!(SceneSnapshot::new(project).is_err());
        let mut project = fixture();
        project.scene.entities[0].id = Uuid::nil();
        assert!(SceneSnapshot::new(project).is_err());
        let snapshot = SceneSnapshot::new(fixture()).unwrap();
        for limit in [0, 201, usize::MAX] {
            assert_eq!(
                snapshot.page_at(EntityFilter::All, 0, limit).unwrap_err(),
                QueryError::InvalidLimit
            );
        }
        for offset in [4, usize::MAX] {
            assert_eq!(
                snapshot.page_at(EntityFilter::All, offset, 1).unwrap_err(),
                QueryError::InvalidOffset
            );
        }
        let end = snapshot.page_at(EntityFilter::All, 3, 200).unwrap();
        assert!(end.items.is_empty() && end.next_cursor.is_none());
        let mut project = fixture();
        project.scene.entities.clear();
        let empty = SceneSnapshot::new(project).unwrap();
        assert!(
            empty
                .list(EntityFilter::All, 1, None)
                .unwrap()
                .items
                .is_empty()
        );
    }

    #[test]
    fn maximum_scene_pages_exactly_once() {
        let mut project = fixture();
        let entity = project.scene.entities[0].clone();
        project.scene.entities = (1..=4096)
            .rev()
            .map(|id| {
                let mut entity = entity.clone();
                entity.id = Uuid::from_u128(id);
                entity.parent = None;
                entity
            })
            .collect();
        let snapshot = SceneSnapshot::new(project).unwrap();
        assert_eq!(
            snapshot
                .list(EntityFilter::All, DEFAULT_PAGE_ITEMS, None)
                .unwrap()
                .items
                .len(),
            50
        );
        let mut cursor = None;
        let mut seen = Vec::new();
        loop {
            let page = snapshot
                .list(EntityFilter::All, MAX_PAGE_ITEMS, cursor.as_ref())
                .unwrap();
            seen.extend(ids(&page).into_iter().map(|id| id.as_u128()));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(seen, (1..=4096).collect::<Vec<_>>());
    }

    fn cube3d() -> LoadedProject {
        let manifest = ProjectManifest::parse(include_bytes!(
            "../../../samples/cube3d-project/luxury.project.json"
        ))
        .unwrap();
        let scene = Scene::parse(
            include_bytes!("../../../samples/cube3d-project/main.scene.json"),
            &manifest,
        )
        .unwrap();
        LoadedProject {
            manifest,
            scene,
            models: Vec::new(),
            audio: Vec::new(),
        }
    }

    /// 3D read path over the real sample: a 2D document has no 3D
    /// collection, the summary exposes only the scalars, bodies/triggers are
    /// UUID-sorted pages with the same limit bounds, lookups are by UUID, and
    /// cursors are bound to identity, collection and limit.
    #[test]
    fn scene3d_queries_are_sorted_paged_and_cursor_bound() {
        // 2D document: no 3D data, not an empty list pretending to be one.
        let two_d = SceneSnapshot::new(fixture()).unwrap();
        assert!(two_d.scene3d_summary().is_none());
        assert_eq!(
            two_d
                .scene3d_page_at(Scene3DKind::Bodies, 0, 10)
                .unwrap_err(),
            QueryError::NotFound
        );
        assert_eq!(
            two_d.body3d(Uuid::from_u128(1)).unwrap_err(),
            QueryError::NotFound
        );

        let snapshot = SceneSnapshot::new(cube3d()).unwrap();
        let summary = snapshot.scene3d_summary().expect("scene3d");
        assert_eq!(summary.body_count, 3);
        assert_eq!(summary.trigger_count, 1);
        assert!((summary.speed - 4.0).abs() < 1e-6);
        assert!((summary.gravity - 9.81).abs() < 1e-4);
        assert!(summary.camera.is_some());
        assert_eq!(
            summary.character,
            snapshot.scene3d_summary().unwrap().character
        );

        // Pages are in UUID order regardless of document order.
        let bodies = snapshot
            .scene3d_page_at(Scene3DKind::Bodies, 0, 10)
            .unwrap()
            .page;
        assert_eq!(bodies.kind, "bodies");
        assert_eq!(bodies.total, 3);
        let Scene3DItems::Bodies(items) = &bodies.items else {
            panic!("bodies page must carry bodies");
        };
        let ids: Vec<_> = items.iter().map(|body| body.body_id).collect();
        assert!(
            ids.windows(2).all(|pair| pair[0] < pair[1]),
            "UUID order: {ids:?}"
        );
        assert!(items.iter().any(|body| body.dynamic) && items.iter().any(|body| !body.dynamic));
        assert!(bodies.next_offset.is_none());

        let triggers = snapshot
            .scene3d_page_at(Scene3DKind::Triggers, 0, 10)
            .unwrap()
            .page;
        let Scene3DItems::Triggers(items) = &triggers.items else {
            panic!("triggers page must carry triggers");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, TriggerKind::Goal);

        // Lookup by UUID and NotFound for unknown.
        assert_eq!(snapshot.body3d(ids[0]).unwrap().body_id, ids[0]);
        assert_eq!(
            snapshot.body3d(Uuid::from_u128(999)).unwrap_err(),
            QueryError::NotFound
        );

        // Same bounds as 2D pages.
        for limit in [0, 201, usize::MAX] {
            assert_eq!(
                snapshot
                    .scene3d_page_at(Scene3DKind::Bodies, 0, limit)
                    .unwrap_err(),
                QueryError::InvalidLimit
            );
        }
        assert_eq!(
            snapshot
                .scene3d_page_at(Scene3DKind::Bodies, 4, 10)
                .unwrap_err(),
            QueryError::InvalidOffset
        );

        // Paging with a cursor walks every body exactly once.
        let first = snapshot.scene3d_list(Scene3DKind::Bodies, 2, None).unwrap();
        assert_eq!(first.page.items_serialized_len(), 2);
        let cursor = first
            .next_cursor
            .expect("3 bodies with limit 2 has a next page");
        // Cursor is bound to collection and limit.
        assert_eq!(
            snapshot
                .scene3d_list(Scene3DKind::Triggers, 2, Some(&cursor))
                .unwrap_err(),
            QueryError::CursorExpired
        );
        assert_eq!(
            snapshot
                .scene3d_list(Scene3DKind::Bodies, 3, Some(&cursor))
                .unwrap_err(),
            QueryError::CursorExpired
        );
        let second = snapshot
            .scene3d_list(Scene3DKind::Bodies, 2, Some(&cursor))
            .unwrap();
        assert_eq!(second.page.items_serialized_len(), 1);
        assert!(second.page.next_offset.is_none());
        // Bound to snapshot identity.
        let other = SceneSnapshot::new(cube3d()).unwrap();
        assert_eq!(
            other
                .scene3d_list(Scene3DKind::Bodies, 2, Some(&cursor))
                .unwrap_err(),
            QueryError::CursorExpired
        );
    }
}
