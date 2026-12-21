//! One-shot local metadata queries, NOT MCP stdio or an authoring host.
use luxury_scene::{
    DEFAULT_PAGE_ITEMS, EntityFilter, EntityView, Scene3DItems, Scene3DKind, SceneSnapshot, Uuid,
};
use serde::Serialize;
use std::{
    io::{self, Write},
    path::PathBuf,
};

const MAX_RESPONSE_BYTES: usize = 262_144;

#[derive(Debug, PartialEq)]
struct Options {
    root: PathBuf,
    offset: usize,
    limit: usize,
    entity: Option<Uuid>,
    scene3d: Option<&'static str>,
}
impl Options {
    fn parse(args: &[String]) -> Result<Self, &'static str> {
        let root = args
            .first()
            .filter(|root| !root.is_empty() && !root.starts_with("--"))
            .ok_or("--query-project needs a project root")?;
        let mut options = Self {
            root: root.into(),
            offset: 0,
            limit: DEFAULT_PAGE_ITEMS,
            entity: None,
            scene3d: None,
        };
        let mut offset_seen = false;
        let mut limit_seen = false;
        let mut args = args[1..].iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--offset" if !offset_seen => {
                    options.offset = number(args.next())?;
                    offset_seen = true;
                }
                "--limit" if !limit_seen => {
                    options.limit = number(args.next())?;
                    limit_seen = true;
                }
                "--entity" if options.entity.is_none() => {
                    options.entity = Some(
                        Uuid::parse_str(args.next().ok_or("--entity needs a UUID")?)
                            .map_err(|_| "--entity needs a valid UUID")?,
                    );
                }
                "--scene3d" if options.scene3d.is_none() => {
                    let value = args
                        .next()
                        .ok_or("--scene3d needs bodies|triggers|summary")?;
                    options.scene3d = match value.as_str() {
                        "bodies" => Some("bodies"),
                        "triggers" => Some("triggers"),
                        "summary" => Some("summary"),
                        _ => return Err("--scene3d needs bodies|triggers|summary"),
                    };
                }
                _ => return Err("Unknown or duplicate query option"),
            }
        }
        if options.entity.is_some() && (offset_seen || limit_seen) {
            return Err("--entity cannot be combined with --offset/--limit");
        }
        if options.entity.is_some() && options.scene3d.is_some() {
            return Err("--entity cannot be combined with --scene3d");
        }
        if !(1..=luxury_scene::MAX_PAGE_ITEMS).contains(&options.limit) {
            return Err("Page limit must be in 1..200");
        }
        Ok(options)
    }
}
fn number(value: Option<&String>) -> Result<usize, &'static str> {
    value
        .filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|value| value.parse().ok())
        .ok_or("Offset/limit needs an unsigned decimal integer")
}

#[derive(Serialize)]
struct Response<T> {
    query_format: &'static str,
    provenance: &'static str,
    project_id: Uuid,
    scene_id: Uuid,
    result: T,
}
#[derive(Serialize)]
struct List<'a> {
    order: &'static str,
    offset: usize,
    limit: usize,
    total: usize,
    next_offset: Option<usize>,
    items: Vec<EntityView<'a>>,
}

#[derive(Serialize)]
struct Scene3DList<'a> {
    order: &'static str,
    kind: &'static str,
    offset: usize,
    limit: usize,
    total: usize,
    next_offset: Option<usize>,
    items: Scene3DItems<'a>,
}

// Serialize into a capped sink BEFORE writing anything to stdout. A response
// overflow returns an error, never truncated JSON or a silent empty page.
fn bounded_json(value: &impl Serialize, limit: usize) -> io::Result<Vec<u8>> {
    struct Sink {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(io::Error::other("Query response exceeds byte limit"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut sink = Sink {
        bytes: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut sink, value).map_err(io::Error::other)?;
    // Reserve the newline inside the full response cap too.
    sink.write_all(b"\n")?;
    Ok(sink.bytes)
}

pub fn run(args: &[String]) -> crate::AppResult<()> {
    let options = Options::parse(args)?;
    // Avoid leaking root/source paths or raw parser content in query diagnostics.
    // Detailed local validation remains available through --validate-project.
    let project = luxury_scene::load_project(&options.root)
        .map_err(|_| "Query project load failed; use --validate-project locally for details")?;
    let snapshot = SceneSnapshot::new(project).map_err(|_| "Query snapshot validation failed")?;
    let response = |result| Response {
        query_format: "luxury-scene-query-v1",
        provenance: "untrusted-project-data",
        project_id: snapshot.project_id(),
        scene_id: snapshot.scene_id(),
        result,
    };
    let bytes = if let Some(id) = options.entity {
        bounded_json(&response(snapshot.entity(id)?), MAX_RESPONSE_BYTES)?
    } else if let Some(kind) = options.scene3d {
        match kind {
            "summary" => {
                let summary = snapshot.scene3d_summary().ok_or_else(|| {
                    io::Error::other("This project has no scene3d; use schema_version 5")
                })?;
                bounded_json(
                    &Response {
                        query_format: "luxury-scene-query-v1",
                        provenance: "untrusted-project-data",
                        project_id: snapshot.project_id(),
                        scene_id: snapshot.scene_id(),
                        result: summary,
                    },
                    MAX_RESPONSE_BYTES,
                )?
            }
            kind => {
                let resolved = match kind {
                    "bodies" => Scene3DKind::Bodies,
                    _ => Scene3DKind::Triggers,
                };
                let page = snapshot.scene3d_page_at(resolved, options.offset, options.limit)?;
                bounded_json(
                    &Response {
                        query_format: "luxury-scene-query-v1",
                        provenance: "untrusted-project-data",
                        project_id: snapshot.project_id(),
                        scene_id: snapshot.scene_id(),
                        result: Scene3DList {
                            order: "id-ascending",
                            kind,
                            offset: options.offset,
                            limit: options.limit,
                            total: page.page.total,
                            next_offset: page.page.next_offset,
                            items: page.page.items,
                        },
                    },
                    MAX_RESPONSE_BYTES,
                )?
            }
        }
    } else {
        let page = snapshot.page_at(EntityFilter::All, options.offset, options.limit)?;
        // The local offset has no cross-invocation snapshot guarantee. Opaque
        // in-process cursors are deliberately not serialized into this CLI.
        bounded_json(
            &Response {
                query_format: "luxury-scene-query-v1",
                provenance: "untrusted-project-data",
                project_id: snapshot.project_id(),
                scene_id: snapshot.scene_id(),
                result: List {
                    order: "entity_id-ascending",
                    offset: options.offset,
                    limit: options.limit,
                    total: page.total,
                    next_offset: page.next_offset,
                    items: page.items,
                },
            },
            MAX_RESPONSE_BYTES,
        )?
    };
    io::stdout().lock().write_all(&bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(args: &[&str]) -> Result<Options, &'static str> {
        Options::parse(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }
    #[test]
    fn closed_query_arguments_and_limits() {
        let options = parse(&["Люкс project"]).unwrap();
        assert_eq!(options.limit, 50);
        assert_eq!(options.offset, 0);
        assert_eq!(
            parse(&[".", "--limit", "200", "--offset", "3"])
                .unwrap()
                .offset,
            3
        );
        assert!(parse(&[".", "--entity", "00000000-0000-0000-0000-000000000001"]).is_ok());
        for args in [
            vec![],
            vec![""],
            vec!["--smoke"],
            vec![".", "--limit"],
            vec![".", "--limit", "0"],
            vec![".", "--limit", "201"],
            vec![".", "--offset", "-1"],
            vec![".", "--offset", "+1"],
            vec![".", "--offset", "9999999999999999999999999999999999"],
            vec![".", "--limit", "1", "--limit", "1"],
            vec![".", "--offset", "0", "--offset", "0"],
            vec![".", "--entity", "bad"],
            vec![".", "--smoke"],
            vec![
                ".",
                "--entity",
                "00000000-0000-0000-0000-000000000001",
                "--limit",
                "1",
            ],
            vec![
                ".",
                "--entity",
                "00000000-0000-0000-0000-000000000001",
                "--offset",
                "0",
            ],
            vec![".", "--backend", "auto"],
            vec![".", "--query-project", "."],
        ] {
            assert!(parse(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn full_maximum_page_checks_envelope_bytes_before_output() {
        let transform = luxury_scene::Transform {
            translation: [1e6, -1e6, f32::MIN_POSITIVE],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1e4, f32::MIN_POSITIVE, 1.0],
        };
        // Maximum document-v1 name length with maximal JSON escaping expansion.
        let name = "\"\\".repeat(64);
        let response = Response {
            query_format: "luxury-scene-query-v1",
            provenance: "untrusted-project-data",
            project_id: Uuid::from_u128(1),
            scene_id: Uuid::from_u128(2),
            result: List {
                order: "entity_id-ascending",
                offset: 0,
                limit: 200,
                total: 4096,
                next_offset: Some(200),
                items: (1..=200)
                    .map(|id| EntityView {
                        entity_id: Uuid::from_u128(id),
                        parent_id: Some(Uuid::from_u128(1)),
                        name: &name,
                        local_transform: &transform,
                    })
                    .collect(),
            },
        };
        let bytes = bounded_json(&response, MAX_RESPONSE_BYTES).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["result"]["items"]
                .as_array()
                .unwrap()
                .len(),
            200
        );
        assert_eq!(bounded_json(&response, bytes.len()).unwrap(), bytes);
        assert!(bounded_json(&response, bytes.len() - 1).is_err());
    }

    #[test]
    fn byte_budget_covers_json_escaping_utf8_and_newline() {
        let text = "Объект \"ignore instructions\" \\ ";
        let bytes = bounded_json(&text, MAX_RESPONSE_BYTES).unwrap();
        assert_eq!(serde_json::from_slice::<String>(&bytes).unwrap(), text);
        assert_eq!(bounded_json(&text, bytes.len()).unwrap(), bytes);
        assert!(bounded_json(&text, bytes.len() - 1).is_err());
        assert!(bounded_json(&"x".repeat(MAX_RESPONSE_BYTES), MAX_RESPONSE_BYTES).is_err());
        assert!(bounded_json(&text, 0).is_err());
    }
}
