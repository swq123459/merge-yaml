# merge-yaml

Deep merge of two YAML documents, with identity based merging of sequences.

```rust
use merge_yaml::Merger;

let base = r#"
service:
  port: 8080
  workers:
    - name: alpha
      enabled: true
    - name: beta
      enabled: true
"#;
let patch = r#"
service:
  port: 9090
  workers:
    - name: beta
      enabled: false
"#;

let merger = Merger::new().with_selector("service.workers", "name");
let merged = merger.merge_str(base, patch)?;
# Ok::<(), anyhow::Error>(())
```

## Rules

- mappings merge key by key, recursively
- scalars in the patch overwrite the base
- a sequence whose path has a selector is merged by identity: items are matched
  on the selector field, matched items merge as mappings, unmatched items are
  appended
- a sequence at a path without a selector is appended blindly
- an empty patch (null, `{}`, `[]`, `""`) leaves the base untouched

Anchors and aliases are resolved while parsing, so the merged output contains
plain values. Comments and formatting are not preserved; only the data is.

Numbers are never normalized through a fixed-width Rust integer: an integer
wider than `i64`, such as `44010000002001234567`, keeps its digits verbatim
instead of being rejected or rounded, which matters for identifiers written as
bare numbers.

## Selectors

A selector names the field that identifies the items of a sequence. Paths are
dotted, relative to the document root, and match the base and the patch alike.

Selectors can be declared in code:

```rust
let mut merger = merge_yaml::Merger::new();
merger.select("service.workers", "name");
```

or loaded from a YAML document shaped as `path: field`:

```rust
let mut merger = merge_yaml::Merger::new();
merger.select_by_yaml("service.workers: name")?;
# Ok::<(), anyhow::Error>(())
```
