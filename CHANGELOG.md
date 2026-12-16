# Changelog

All notable changes to this project will be documented in this file.

## [0.1.1]

- parse and emit with `yaml-rust2` instead of the deprecated `serde_yaml`
- integers wider than `i64` keep their digits instead of failing to parse

## [0.1.0]

Initial release.

- deep merge of two YAML documents, left biased towards the base
- mappings merged key by key, scalars in the patch overwrite the base
- sequences merged by an identity field registered per path
- selectors declared in code or loaded from a `path: field` YAML document
- empty patches are a no-op
