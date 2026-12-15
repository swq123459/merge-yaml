use merge_yaml::Merger;
use serde_yaml::Value;
use std::fs;
use std::path::Path;

fn data(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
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

    let expected: serde_json::Value =
        serde_json::from_str(&data("expected.json")).expect("golden json should parse");
    let expected_yaml = serde_yaml::to_value(&expected).expect("golden json to yaml");
    let actual: Value = serde_yaml::from_str(&merged).expect("merged output should be yaml");

    assert_eq!(actual, expected_yaml);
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
    let actual: Value = serde_yaml::from_str(&merged).expect("merged output should be yaml");
    let base: Value = serde_yaml::from_str(&data("full.yaml")).expect("base should be yaml");

    let names = |document: &Value| -> Vec<String> {
        document["config"]["plugin"]
            .as_sequence()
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

    let once: Value = serde_yaml::from_str(&once).expect("yaml");
    let twice: Value = serde_yaml::from_str(&twice).expect("yaml");
    assert_eq!(once, twice);
}
