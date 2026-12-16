use merge_yaml::Merger;
use std::fs;
use std::path::Path;
use yaml_rust2::{Yaml, YamlLoader};

fn data(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn yaml(text: &str) -> Yaml {
    let mut documents = YamlLoader::load_from_str(text).expect("fixture should be valid yaml");
    assert_eq!(documents.len(), 1, "fixture holds a single document");
    documents.pop().expect("one document")
}

/// Compares two documents by data only, ignoring the order of mapping keys.
fn same(left: &Yaml, right: &Yaml) -> bool {
    match (left, right) {
        (Yaml::Hash(left), Yaml::Hash(right)) => {
            left.len() == right.len()
                && left.iter().all(|(key, left_value)| {
                    right
                        .get(key)
                        .is_some_and(|right_value| same(left_value, right_value))
                })
        }
        (Yaml::Array(left), Yaml::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left_item, right_item)| same(left_item, right_item))
        }
        (Yaml::BadValue, Yaml::BadValue) => true,
        _ => left == right,
    }
}

/// Golden fixture: the merged document must equal what the reference
/// implementation produced for the same three documents.
#[test]
fn golden_full_configuration() {
    let mut merger = Merger::new();
    merger
        .select_by_yaml(data("selectors.yaml"))
        .expect("selectors should parse");

    let merged = merger
        .merge_str(data("full.yaml"), data("licensed.yaml"))
        .expect("merge should succeed");

    let expected = yaml(&data("expected.json"));
    let actual = yaml(&merged);

    assert!(
        same(&actual, &expected),
        "merged document differs from the golden fixture\n\
         expected: {expected:?}\n\
         actual: {actual:?}"
    );
}

#[test]
fn golden_merge_keeps_item_order() {
    let mut merger = Merger::new();
    merger
        .select_by_yaml(data("selectors.yaml"))
        .expect("selectors");

    let merged = merger
        .merge_str(data("full.yaml"), data("licensed.yaml"))
        .expect("merge should succeed");
    let actual = yaml(&merged);
    let base = yaml(&data("full.yaml"));

    let names = |document: &Yaml| -> Vec<String> {
        document["config"]["plugin"]
            .as_vec()
            .expect("plugin is a sequence")
            .iter()
            .map(|item| item["name"].as_str().expect("name is a string").to_string())
            .collect()
    };
    assert_eq!(names(&actual), names(&base));
}

#[test]
fn golden_merge_is_stable_when_repeated() {
    let mut merger = Merger::new();
    merger
        .select_by_yaml(data("selectors.yaml"))
        .expect("selectors");

    let once = merger
        .merge_str(data("full.yaml"), data("licensed.yaml"))
        .expect("first merge");
    let twice = merger
        .merge_str(&once, data("licensed.yaml"))
        .expect("second merge");

    assert_eq!(yaml(&once), yaml(&twice));
}
