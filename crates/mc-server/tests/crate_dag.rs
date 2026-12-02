//! Enforces the workspace crate DAG from `CLAUDE.md` §1.4 by inspecting each
//! crate's `[dependencies]` table. Any forbidden edge fails the build's tests.

const MANIFESTS: &[(&str, &str)] = &[
    ("mc-core", include_str!("../../mc-core/Cargo.toml")),
    ("mc-protocol", include_str!("../../mc-protocol/Cargo.toml")),
    ("mc-network", include_str!("../../mc-network/Cargo.toml")),
    ("mc-storage", include_str!("../../mc-storage/Cargo.toml")),
    ("mc-world", include_str!("../../mc-world/Cargo.toml")),
    ("mc-mod-api", include_str!("../../mc-mod-api/Cargo.toml")),
    ("mc-server", include_str!("../Cargo.toml")),
];

/// Allowed internal dependencies for each crate.
const ALLOWED: &[(&str, &[&str])] = &[
    ("mc-core", &[]),
    ("mc-protocol", &["mc-core"]),
    ("mc-network", &["mc-core", "mc-protocol"]),
    ("mc-storage", &["mc-core"]),
    ("mc-world", &["mc-core"]),
    ("mc-mod-api", &["mc-core", "mc-protocol", "mc-world"]),
    (
        "mc-server",
        &[
            "mc-core",
            "mc-protocol",
            "mc-network",
            "mc-storage",
            "mc-world",
            "mc-mod-api",
        ],
    ),
];

/// Internal (`mc-*`) crates named in the manifest's dependency tables.
fn internal_deps(manifest: &str) -> Vec<String> {
    let mut in_deps = false;
    let mut deps = Vec::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_deps = line.contains("dependencies");
            continue;
        }
        if !in_deps {
            continue;
        }
        let key = line.split(['=', '.']).next().unwrap_or("").trim();
        if key.starts_with("mc-") {
            deps.push(key.to_owned());
        }
    }
    deps
}

#[test]
fn every_crate_respects_the_dag() {
    for (name, manifest) in MANIFESTS {
        let allowed = ALLOWED
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, a)| *a)
            .expect("crate listed in ALLOWED");
        for dep in internal_deps(manifest) {
            assert!(
                allowed.contains(&dep.as_str()),
                "{name} must not depend on {dep}"
            );
        }
    }
}

#[test]
fn parser_detects_internal_dependencies() {
    let sample = "[package]\nname = \"x\"\n\n[dependencies]\nmc-core.workspace = true\nmc-world = { path = \"../mc-world\" }\ntokio.workspace = true\n\n[lints]\nworkspace = true\n";
    assert_eq!(internal_deps(sample), vec!["mc-core", "mc-world"]);
}
