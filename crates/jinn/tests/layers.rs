//! The onion stays an onion: every crate may depend only on the layers inside it.
//!
//! ```text
//! domain    jinn-diff ← jinn-core ← jinn-editor          no I/O
//! adapters  jinn-sys, jinn-fs, jinn-git, jinn-term,       the outside world, behind
//!           jinn-store, jinn-brain                         domain types
//! ui        jinn-ui                                        domain (+ jinn-term's live grid)
//! root      jinn                                           wires everything
//! ```
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::Path;

/// Each crate and the Jinn crates it may use.
const ALLOWED: &[(&str, &[&str])] = &[
    ("jinn-diff", &[]),
    ("jinn-core", &["jinn-diff"]),
    ("jinn-editor", &["jinn-core"]),
    ("jinn-sys", &["jinn-core"]),
    ("jinn-fs", &["jinn-core"]),
    ("jinn-git", &["jinn-core", "jinn-diff", "jinn-sys"]),
    ("jinn-term", &["jinn-core", "jinn-sys"]),
    ("jinn-store", &[]),
    ("jinn-brain", &["jinn-core", "jinn-sys"]),
    // The terminal pane draws the emulator's grid directly: copying it into a domain type
    // every frame would cost more than the rule is worth.
    (
        "jinn-ui",
        &["jinn-core", "jinn-editor", "jinn-diff", "jinn-term"],
    ),
    (
        "jinn",
        &[
            "jinn-core",
            "jinn-editor",
            "jinn-diff",
            "jinn-sys",
            "jinn-fs",
            "jinn-git",
            "jinn-term",
            "jinn-store",
            "jinn-brain",
            "jinn-ui",
        ],
    ),
];

/// The `jinn-*` names in a manifest's `[dependencies]` table.
fn jinn_deps(manifest: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_deps = line == "[dependencies]";
            continue;
        }
        if in_deps && line.starts_with("jinn") {
            let name: String = line
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            out.insert(name);
        }
    }
    out
}

#[test]
fn every_crate_depends_only_on_inner_layers() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut seen = BTreeSet::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let dir = entry.unwrap().path();
        let Ok(manifest) = std::fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let allowed = ALLOWED
            .iter()
            .find(|(c, _)| *c == name)
            .unwrap_or_else(|| panic!("{name}: a new crate needs a place in ALLOWED"))
            .1;
        for dep in jinn_deps(&manifest) {
            assert!(
                allowed.contains(&dep.as_str()),
                "{name} must not depend on {dep}: it is not an inner layer"
            );
        }
        seen.insert(name);
    }
    for (name, _) in ALLOWED {
        assert!(seen.contains(*name), "{name} is listed but missing");
    }
}
