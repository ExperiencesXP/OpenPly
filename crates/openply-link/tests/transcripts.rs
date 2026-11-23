//! Replays the golden transcripts in `spec/link/transcripts/` against the real dispatcher.
//!
//! OpenSkak vendors that folder and runs the same fixtures from TypeScript, so these assertions
//! are the cross-repo contract: a change here means the extension must change too.
//!
//! Two placeholders keep the fixtures stable without weakening them:
//!
//! * `"<version>"` matches any string (the host's own version numbers);
//! * `"<clock>"` matches any integer (wall-clock fields such as `at` and `generatedAt`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openply_link::fake::FakeBackend;
use openply_link::server::{Backend, FrameSink, Server};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Deserialize)]
struct Transcript {
    name: String,
    #[allow(dead_code)]
    protocol: String,
    backend: String,
    #[allow(dead_code)]
    notes: String,
    steps: Vec<Step>,
}

#[derive(Debug, Deserialize)]
struct Step {
    request: Value,
    responses: Vec<Value>,
}

fn spec_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("spec")
        .join("link")
}

fn transcript_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(spec_dir().join("transcripts"))
        .expect("spec/link/transcripts exists")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no transcripts found");
    paths
}

fn backend_for(kind: &str) -> Arc<dyn Backend> {
    match kind {
        "standard" => Arc::new(FakeBackend::standard()),
        "with-analysis" => Arc::new(FakeBackend::with_sample_analysis()),
        "unconfigured" => Arc::new(FakeBackend::unconfigured()),
        other => panic!("transcript names an unknown backend \"{other}\""),
    }
}

/// Compares an expected frame with the frame the host produced.
fn check(expected: &Value, actual: &Value, path: &str) -> Result<(), String> {
    match expected {
        Value::String(placeholder) if placeholder == "<version>" => match actual {
            Value::String(_) => Ok(()),
            other => Err(format!("{path}: expected a version string, got {other}")),
        },
        Value::String(placeholder) if placeholder == "<clock>" => match actual {
            Value::Number(number) if number.is_i64() || number.is_u64() => Ok(()),
            other => Err(format!("{path}: expected a clock integer, got {other}")),
        },
        Value::Number(number) => match actual {
            Value::Number(actual_number) => {
                let expected_f = number.as_f64().unwrap_or(f64::NAN);
                let actual_f = actual_number.as_f64().unwrap_or(f64::NAN);
                if (expected_f - actual_f).abs() < f64::EPSILON {
                    Ok(())
                } else {
                    Err(format!("{path}: expected {expected_f}, got {actual_f}"))
                }
            }
            other => Err(format!("{path}: expected a number, got {other}")),
        },
        Value::Object(expected_map) => {
            let actual_map = actual
                .as_object()
                .ok_or_else(|| format!("{path}: expected an object, got {actual}"))?;
            for (key, expected_value) in expected_map {
                let actual_value = actual_map
                    .get(key)
                    .ok_or_else(|| format!("{path}.{key}: missing in the host's frame"))?;
                check(expected_value, actual_value, &format!("{path}.{key}"))?;
            }
            for key in actual_map.keys() {
                if !expected_map.contains_key(key) {
                    return Err(format!(
                        "{path}.{key}: the host sent a field the spec does not declare"
                    ));
                }
            }
            Ok(())
        }
        Value::Array(expected_items) => {
            let actual_items = actual
                .as_array()
                .ok_or_else(|| format!("{path}: expected an array, got {actual}"))?;
            if expected_items.len() != actual_items.len() {
                return Err(format!(
                    "{path}: expected {} items, got {}",
                    expected_items.len(),
                    actual_items.len()
                ));
            }
            for (index, (expected_item, actual_item)) in
                expected_items.iter().zip(actual_items).enumerate()
            {
                check(expected_item, actual_item, &format!("{path}[{index}]"))?;
            }
            Ok(())
        }
        other => {
            if other == actual {
                Ok(())
            } else {
                Err(format!("{path}: expected {other}, got {actual}"))
            }
        }
    }
}

#[test]
fn every_golden_transcript_replays_against_the_dispatcher() {
    let mut played = 0;
    for path in transcript_paths() {
        let text = std::fs::read_to_string(&path).expect("read transcript");
        let transcript: Transcript = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));

        let frames = Arc::new(Mutex::new(Vec::new()));
        let collected = Arc::clone(&frames);
        let sink = FrameSink::new(move |frame: Value| {
            collected.lock().expect("frame lock").push(frame);
        });
        let mut server = Server::new(backend_for(&transcript.backend), sink);

        for (index, step) in transcript.steps.iter().enumerate() {
            server.handle(step.request.clone());
            let produced = std::mem::take(&mut *frames.lock().expect("frame lock"));
            assert_eq!(
                produced.len(),
                step.responses.len(),
                "{} step {} sent {} frame(s), the transcript expects {}: {produced:#?}",
                transcript.name,
                index,
                produced.len(),
                step.responses.len()
            );
            for (position, (expected, actual)) in
                step.responses.iter().zip(produced.iter()).enumerate()
            {
                check(
                    expected,
                    actual,
                    &format!("{}/step{}/frame{position}", transcript.name, index),
                )
                .unwrap_or_else(|error| panic!("{}\nrequest: {}", error, step.request));
            }
            played += 1;
        }
    }
    assert!(
        played >= 30,
        "expected the transcripts to cover the protocol, got {played} steps"
    );
}

/// Every schema file must be a self-consistent draft 2020-12 schema whose `$ref`s resolve.
#[test]
fn schemas_are_well_formed_and_self_contained() {
    let root = spec_dir().join("schemas");
    let mut files = Vec::new();
    collect_schemas(&root, &mut files);
    assert!(
        files.len() >= 25,
        "expected a schema per message, got {}",
        files.len()
    );

    for path in &files {
        let text = std::fs::read_to_string(path).expect("read schema");
        let schema: Value = serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert_eq!(
            schema["$schema"],
            "https://json-schema.org/draft/2020-12/schema",
            "{}",
            path.display()
        );
        assert!(schema["$id"].is_string(), "{} has no $id", path.display());
        assert!(
            schema.get("title").is_some(),
            "{} has no title",
            path.display()
        );
        let mut refs = Vec::new();
        collect_refs(&schema, &mut refs);
        for reference in refs {
            assert!(
                !reference.contains('#'),
                "{} uses a fragment ref {reference}",
                path.display()
            );
            let target = path.parent().expect("dir").join(&reference);
            assert!(
                target.is_file(),
                "{} refs {reference} which does not exist",
                path.display()
            );
        }
    }
}

/// Each message type a transcript uses must be described by a schema.
#[test]
fn every_transcript_message_type_has_a_schema() {
    let mut request_types = Vec::new();
    let mut response_types = Vec::new();
    for path in schema_files(&spec_dir().join("schemas").join("requests")) {
        collect_type_names(&path, &mut request_types);
    }
    for path in schema_files(&spec_dir().join("schemas").join("responses")) {
        collect_type_names(&path, &mut response_types);
    }
    // `error` is a frame of its own and lives with the shared types.
    for path in schema_files(&spec_dir().join("schemas").join("types")) {
        collect_type_names(&path, &mut response_types);
    }

    for path in transcript_paths() {
        let text = std::fs::read_to_string(&path).expect("read transcript");
        let transcript: Transcript = serde_json::from_str(&text).expect("parse transcript");
        for step in &transcript.steps {
            let kind = step.request["type"]
                .as_str()
                .expect("every request names its type");
            // A request the host refuses as an unknown type is, by definition, not in the spec.
            let refused_as_unknown = step
                .responses
                .iter()
                .any(|response| response["code"] == "unsupported_message");
            assert!(
                refused_as_unknown || request_types.iter().any(|known| known == kind),
                "{}: request type \"{kind}\" has no schema",
                transcript.name
            );
            for response in &step.responses {
                let kind = response["type"]
                    .as_str()
                    .expect("every response names its type");
                assert!(
                    response_types.iter().any(|known| known == kind),
                    "{}: response type \"{kind}\" has no schema",
                    transcript.name
                );
                if kind == "result"
                    && let Some(payload) = response["payload"]["type"].as_str()
                {
                    assert!(
                        response_types.iter().any(|known| known == payload),
                        "{}: payload type \"{payload}\" has no schema",
                        transcript.name
                    );
                }
            }
        }
    }
}

fn schema_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("schema directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    files.sort();
    files
}

fn collect_schemas(root: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(root).expect("schema root") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            collect_schemas(&path, out);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            out.push(path);
        }
    }
}

fn collect_refs(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                if key == "$ref"
                    && let Some(reference) = item.as_str()
                {
                    out.push(reference.to_string());
                } else {
                    collect_refs(item, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_refs(item, out);
            }
        }
        _ => {}
    }
}

fn collect_type_names(path: &Path, out: &mut Vec<String>) {
    let text = std::fs::read_to_string(path).expect("read schema");
    let schema: Value = serde_json::from_str(&text).expect("parse schema");
    let mut stack = vec![&schema];
    while let Some(value) = stack.pop() {
        match value {
            Value::Object(map) => {
                if let Some(type_field) = map.get("properties").and_then(|props| props.get("type"))
                {
                    if let Some(name) = type_field.get("const").and_then(Value::as_str) {
                        out.push(name.to_string());
                    }
                    if let Some(names) = type_field.get("enum").and_then(Value::as_array) {
                        for name in names {
                            if let Some(name) = name.as_str() {
                                out.push(name.to_string());
                            }
                        }
                    }
                }
                for item in map.values() {
                    stack.push(item);
                }
            }
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
}
