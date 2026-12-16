//! Deep merge of two YAML documents.
//!
//! The merge is *left biased*: values from the patch are only ever placed into
//! the base, never the other way around.
//!
//! - mappings are merged key by key, recursively
//! - scalars in the patch overwrite the base
//! - sequences are merged by identity: for every path registered with
//!   [`Merger::select`], items are matched on that field, matched items are
//!   merged as mappings, unmatched items are appended
//! - sequences at a path without a selector are appended blindly
//!
//! Comments and formatting of the base document are not preserved; only the
//! data is.

#![doc = include_str!("../README.md")]

use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

/// Path separator used for selector and error paths, e.g. `config.plugins`.
const PATH_SEPARATOR: char = '.';
const MAPPING_KIND: &str = "a mapping";
const NULL_KIND: &str = "null";
const NUMBER_KIND: &str = "a number";
const DOCUMENT_START: &str = "---\n";

/// Merges YAML documents with an explicit identity policy for sequences.
#[derive(Debug, Default, Clone)]
pub struct Merger {
    selectors: HashMap<String, String>,
}

impl Merger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `field` as the identity of items in the sequence at `path`.
    #[must_use]
    pub fn with_selector(mut self, path: impl AsRef<str>, field: impl AsRef<str>) -> Self {
        self.select(path, field);
        self
    }

    /// Registers `field` as the identity of items in the sequence at `path`.
    pub fn select(&mut self, path: impl AsRef<str>, field: impl AsRef<str>) {
        self.selectors
            .insert(path.as_ref().to_string(), field.as_ref().to_string());
    }

    /// Registers every selector declared in a YAML document shaped as
    /// `path: field`. An empty document declares nothing.
    pub fn select_by_yaml(&mut self, declarations: impl AsRef<str>) -> Result<()> {
        let declarations = declarations.as_ref();
        if declarations.trim().is_empty() {
            return Ok(());
        }
        let value: Yaml =
            parse(declarations).context("selector declarations are not valid YAML")?;
        if value.is_null() {
            return Ok(());
        }
        let mapping = value
            .as_hash()
            .ok_or_else(|| anyhow!("selector declarations must be a mapping"))?;
        for (path, field) in mapping {
            let path = path
                .as_str()
                .ok_or_else(|| anyhow!("selector path {path:?} is not a string"))?;
            let field = field
                .as_str()
                .ok_or_else(|| anyhow!("selector field of `{path}` is not a string"))?;
            self.select(path, field);
        }
        Ok(())
    }

    /// Parses both documents, merges the patch into the base and returns the
    /// merged document.
    pub fn merge_str(&self, base: impl AsRef<str>, patch: impl AsRef<str>) -> Result<String> {
        let mut base = parse(base.as_ref()).context("parse base document")?;
        let patch = parse(patch.as_ref()).context("parse patch document")?;
        self.merge(&mut base, &patch)?;
        dump(&base)
    }

    /// Merges `patch` into `base` in place.
    fn merge(&self, base: &mut Yaml, patch: &Yaml) -> Result<()> {
        if is_absent(patch) {
            return Ok(());
        }
        let base_kind = kind(base);
        let base_mapping = base
            .as_mut_hash()
            .ok_or_else(|| anyhow!("base document must be a mapping, got {base_kind}"))?;
        self.merge_mapping(base_mapping, patch, "")
    }

    fn merge_mapping(&self, base: &mut Hash, patch: &Yaml, path: &str) -> Result<()> {
        let patch_mapping = patch
            .as_hash()
            .ok_or_else(|| anyhow!("path `{path}`: expected a mapping, got {}", kind(patch)))?;
        for (key, patch_child) in patch_mapping {
            let key = key
                .as_str()
                .ok_or_else(|| anyhow!("path `{path}`: key {key:?} is not a string"))?;
            let child_path = join_path(path, key);
            match base.get_mut(&Yaml::String(key.to_string())) {
                Some(base_child) => {
                    self.merge_child(base_child, patch_child, &child_path)?;
                }
                None => {
                    base.insert(Yaml::String(key.to_string()), patch_child.clone());
                }
            }
        }
        Ok(())
    }

    fn merge_child(&self, base: &mut Yaml, patch: &Yaml, path: &str) -> Result<()> {
        match patch {
            Yaml::Array(patch_items) => {
                let base_kind = kind(base);
                let base_items = base.as_mut_vec().ok_or_else(|| {
                    anyhow!("path `{path}`: cannot merge a sequence into {base_kind}")
                })?;
                self.merge_sequence(base_items, patch_items, path)
            }
            Yaml::Hash(_) => {
                let base_kind = kind(base);
                let base_mapping = base.as_mut_hash().ok_or_else(|| {
                    anyhow!("path `{path}`: cannot merge a mapping into {base_kind}")
                })?;
                self.merge_mapping(base_mapping, patch, path)
            }
            scalar => {
                *base = scalar.clone();
                Ok(())
            }
        }
    }

    fn merge_sequence(&self, base: &mut Array, patch: &Array, path: &str) -> Result<()> {
        for patch_item in patch {
            let Some(index) = self.find_index(base, patch_item, path)? else {
                base.push(patch_item.clone());
                continue;
            };
            if base[index].as_hash().is_none() {
                let base_kind = kind(&base[index]);
                bail!("path `{path}`: item {index} is {base_kind}, cannot merge a mapping into it");
            }
            if patch_item.as_hash().is_none() {
                let patch_kind = kind(patch_item);
                bail!("path `{path}`: patch item {index} is {patch_kind}, expected a mapping");
            }
            let base_item = base[index]
                .as_mut_hash()
                .expect("item is a mapping, checked above");
            self.merge_mapping(base_item, patch_item, path)?;
        }
        Ok(())
    }

    fn find_index(&self, base: &[Yaml], patch_item: &Yaml, path: &str) -> Result<Option<usize>> {
        let Some(field) = self.selectors.get(path).map(String::as_str) else {
            return Ok(None);
        };
        let patch_identity = identity(patch_item, field)
            .ok_or_else(|| anyhow!("path `{path}`: patch item has no identity field `{field}`"))?;
        for (index, base_item) in base.iter().enumerate() {
            let base_identity = identity(base_item, field).ok_or_else(|| {
                anyhow!("path `{path}`: item {index} has no identity field `{field}`")
            })?;
            if base_identity == patch_identity {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }
}

type Hash = yaml_rust2::yaml::Hash;
type Array = yaml_rust2::yaml::Array;

fn identity<'a>(item: &'a Yaml, field: &str) -> Option<&'a Yaml> {
    item.as_hash()?.get(&Yaml::String(field.to_string()))
}

fn parse(document: &str) -> Result<Yaml> {
    let mut documents = YamlLoader::load_from_str(document).context("not a valid YAML document")?;
    if documents.len() > 1 {
        bail!("not a valid YAML document: only one document is supported");
    }
    Ok(documents.pop().unwrap_or(Yaml::Null))
}

fn dump(document: &Yaml) -> Result<String> {
    let mut text = String::new();
    let mut emitter = YamlEmitter::new(&mut text);
    emitter
        .dump(document)
        .context("serialize merged document")?;
    Ok(text
        .strip_prefix(DOCUMENT_START)
        .unwrap_or(&text)
        .to_string())
}

fn is_absent(value: &Yaml) -> bool {
    match value {
        Yaml::Null => true,
        Yaml::Array(items) => items.is_empty(),
        Yaml::Hash(mapping) => mapping.is_empty(),
        Yaml::String(text) => text.is_empty(),
        _ => false,
    }
}

fn join_path(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}{PATH_SEPARATOR}{key}")
    }
}

fn kind(value: &Yaml) -> &'static str {
    match value {
        Yaml::Null => NULL_KIND,
        Yaml::Boolean(_) => "a boolean",
        Yaml::Integer(_) | Yaml::Real(_) => NUMBER_KIND,
        Yaml::String(_) => "a string",
        Yaml::Array(_) => "a sequence",
        Yaml::Hash(_) => MAPPING_KIND,
        Yaml::Alias(_) | Yaml::BadValue => "an unresolved value",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(merger: &Merger, base: &str, patch: &str) -> Yaml {
        let out = merger.merge_str(base, patch).expect("merge should succeed");
        parse(&out).expect("merged output should be valid yaml")
    }

    fn plain(base: &str, patch: &str) -> Yaml {
        merged(&Merger::new(), base, patch)
    }

    fn indexed() -> Merger {
        Merger::new().with_selector("config.items", "id")
    }

    fn yaml(text: &str) -> Yaml {
        parse(text).expect("fixture should be valid yaml")
    }

    #[test]
    fn scalars_overwrite_nested_mappings_keep_siblings() {
        let base = r#"
config:
  api:
    ip: host
  access:
    max: 100
    hub:
      enable: false
  register:
    type: shared
    shared:
      cluster: main
  items:
    - id: alpha
      enable: true
    - id: beta
      enable: true
"#;
        let patch = r#"
config:
  access:
    max: 10
  register:
    shared:
      cluster: denied
  items:
    - id: alpha
      enable: false
    - id: beta
      enable: false
"#;
        let expected = r#"
config:
  api:
    ip: host
  access:
    max: 10
    hub:
      enable: false
  register:
    type: shared
    shared:
      cluster: denied
  items:
    - id: alpha
      enable: false
    - id: beta
      enable: false
"#;
        assert_eq!(merged(&indexed(), base, patch), yaml(expected));
    }

    #[test]
    fn selector_declarations_from_document() {
        let mut merger = Merger::new();
        merger
            .select_by_yaml("config.items: id")
            .expect("declarations should parse");

        let base = r#"
config:
  items:
    - id: alpha
      enable: true
      options:
        level: 1
"#;
        let patch = r#"
config:
  items:
    - id: alpha
      enable: false
"#;
        let expected = r#"
config:
  items:
    - id: alpha
      enable: false
      options:
        level: 1
"#;
        assert_eq!(merged(&merger, base, patch), yaml(expected));
    }

    #[test]
    fn empty_declarations_register_nothing() {
        let mut merger = Merger::new();
        merger.select_by_yaml("").expect("empty document is fine");
        merger
            .select_by_yaml("   \n\n")
            .expect("blank document is fine");
        assert_eq!(merger.selectors.len(), 0);
    }

    #[test]
    fn empty_patch_is_a_no_op() {
        let base = "abc";
        let expected = "abc";
        assert_eq!(plain(base, ""), yaml(expected));
        assert_eq!(plain(base, "null"), yaml(expected));
        assert_eq!(plain(base, "{}"), yaml(expected));
        assert_eq!(plain(base, "[]"), yaml(expected));
    }

    #[test]
    fn sequence_without_selector_is_appended() {
        let base = r#"
config:
  items:
    - id: alpha
"#;
        let patch = r#"
config:
  items:
    - id: alpha
      enable: false
"#;
        let expected = r#"
config:
  items:
    - id: alpha
    - id: alpha
      enable: false
"#;
        assert_eq!(plain(base, patch), yaml(expected));
    }

    #[test]
    fn unmatched_patch_items_are_appended_in_patch_order() {
        let base = r#"
config:
  items:
    - id: alpha
"#;
        let patch = r#"
config:
  items:
    - id: beta
    - id: alpha
      enable: false
    - id: gamma
"#;
        let expected = r#"
config:
  items:
    - id: alpha
      enable: false
    - id: beta
    - id: gamma
"#;
        assert_eq!(merged(&indexed(), base, patch), yaml(expected));
    }

    #[test]
    fn identity_matches_by_value_not_by_position() {
        let base = r#"
config:
  items:
    - id: first
      mark: 1
    - id: second
      mark: 2
"#;
        let patch = r#"
config:
  items:
    - id: second
      mark: 20
"#;
        let expected = r#"
config:
  items:
    - id: first
      mark: 1
    - id: second
      mark: 20
"#;
        assert_eq!(merged(&indexed(), base, patch), yaml(expected));
    }

    #[test]
    fn anchors_and_aliases_resolve_to_their_values() {
        let base = r#"
config:
  api:
    port: &port 8080
  logger:
    prefix: *port
"#;
        let patch = r#"
config:
  logger:
    level: 3
"#;
        let expected = r#"
config:
  api:
    port: 8080
  logger:
    prefix: 8080
    level: 3
"#;
        assert_eq!(plain(base, patch), yaml(expected));
    }

    #[test]
    fn null_patch_value_clears_the_base_value() {
        let base = r#"
config:
  access:
    detail:
      enabled: true
"#;
        let patch = r#"
config:
  access:
    detail:
"#;
        let expected = r#"
config:
  access:
    detail: null
"#;
        assert_eq!(plain(base, patch), yaml(expected));
    }

    #[test]
    fn patch_scalars_replace_base_mappings() {
        let base = r#"
config:
  access:
    detail:
      enabled: true
"#;
        let patch = r#"
config:
  access:
    detail: none
"#;
        let expected = r#"
config:
  access:
    detail: none
"#;
        assert_eq!(plain(base, patch), yaml(expected));
    }

    #[test]
    fn merging_sequence_into_scalar_reports_the_path() {
        let base = "config:\n  items: none\n";
        let patch = "config:\n  items:\n    - id: alpha\n";
        let error = Merger::new()
            .merge_str(base, patch)
            .expect_err("shape mismatch must fail");
        let message = format!("{error:#}");
        assert!(message.contains("config.items"), "{message}");
        assert!(message.contains("a string"), "{message}");
    }

    #[test]
    fn invalid_yaml_reports_which_document_failed() {
        let error = Merger::new()
            .merge_str("config: [\n", "config: {}\n")
            .expect_err("broken base must fail");
        let message = format!("{error:#}");
        assert!(message.contains("base document"), "{message}");
    }

    #[test]
    fn item_without_identity_field_is_rejected() {
        let base = "config:\n  items:\n    - id: alpha\n";
        let patch = "config:\n  items:\n    - enable: false\n";
        let error = indexed()
            .merge_str(base, patch)
            .expect_err("missing identity must fail");
        let message = format!("{error:#}");
        assert!(message.contains("identity field `id`"), "{message}");
    }

    #[test]
    fn merge_in_place_reuses_the_base_document() {
        let mut base = yaml("config:\n  access:\n    max: 100\n");
        let patch = yaml("config:\n  access:\n    max: 10\n");
        indexed()
            .merge(&mut base, &patch)
            .expect("merge should succeed");
        assert_eq!(base, yaml("config:\n  access:\n    max: 10\n"));
    }

    #[test]
    fn integer_beyond_the_i64_range_in_base_is_merged_verbatim() {
        let base = r#"
config:
  access:
    log_number: 44010000002001234567
"#;
        let patch = r#"
config:
  access:
    max: 10
"#;
        let expected = r#"
config:
  access:
    log_number: 44010000002001234567
    max: 10
"#;
        let merger = Merger::new();
        let out = merger
            .merge_str(base, patch)
            .expect("base with an out of range integer must merge");
        assert!(
            out.contains("log_number: 44010000002001234567"),
            "digits must be kept verbatim: {out}"
        );
        assert_eq!(merged(&merger, base, patch), yaml(expected));
    }

    #[test]
    fn integer_beyond_the_i64_range_in_patch_overwrites_the_base() {
        let base = r#"
config:
  access:
    log_number: 10000000000000000001
"#;
        let patch = r#"
config:
  access:
    log_number: 44010000002001234567
"#;
        let expected = r#"
config:
  access:
    log_number: 44010000002001234567
"#;
        assert_eq!(plain(base, patch), yaml(expected));
    }

    #[test]
    fn identity_matches_out_of_range_integers_verbatim() {
        let merger = Merger::new().with_selector("config.items", "id");
        let base = r#"
config:
  items:
    - id: 44010000002001234567
      enable: true
"#;
        let patch = r#"
config:
  items:
    - id: 44010000002001234567
      enable: false
"#;
        let expected = r#"
config:
  items:
    - id: 44010000002001234567
      enable: false
"#;
        assert_eq!(merged(&merger, base, patch), yaml(expected));
    }

    #[test]
    fn quoted_number_stays_a_string() {
        let base = r#"
config:
  access:
    log_number: "44010000002001234567"
"#;
        let patch = r#"
config:
  access:
    max: 10
"#;
        let value = plain(base, patch);
        let log_number = value["config"]["access"]["log_number"]
            .as_str()
            .expect("quoted number stays a string");
        assert_eq!(log_number, "44010000002001234567");
    }

    #[test]
    fn merge_is_idempotent_when_a_selector_matches_everything() {
        let merger = indexed();
        let base = "config:\n  items:\n    - id: alpha\n      enable: true\n";
        let patch = "config:\n  items:\n    - id: alpha\n      enable: false\n";
        let once = merger.merge_str(base, patch).expect("first merge");
        let twice = merger.merge_str(&once, patch).expect("second merge");
        assert_eq!(twice, once);
    }
}
