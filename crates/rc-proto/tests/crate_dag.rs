use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

#[test]
fn workspace_crate_dag_invariants_hold() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .expect("run cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("parse cargo metadata json");
    let packages = json["packages"].as_array().expect("packages array");

    let mut deps_by_pkg: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for pkg in packages {
        let name = pkg["name"].as_str().expect("package name").to_string();
        let mut normal_deps = BTreeSet::new();
        if let Some(deps) = pkg["dependencies"].as_array() {
            for dep in deps {
                // Only check normal (non-dev, non-build) dependencies.
                if dep["kind"].is_null() {
                    if let Some(dep_name) = dep["name"].as_str() {
                        normal_deps.insert(dep_name.to_string());
                    }
                }
            }
        }
        deps_by_pkg.insert(name, normal_deps);
    }

    // L1: rc-proto must remain pure (no transport/runtime/audio codec dependencies).
    let proto_deps = deps_by_pkg.get("rc-proto").expect("rc-proto package");
    for forbidden in ["iroh", "tokio", "rusty-opus", "noq-proto"] {
        assert!(
            !proto_deps.contains(forbidden),
            "rc-proto must not depend on `{forbidden}` (deps: {proto_deps:?})"
        );
    }

    // L1.5: rc-audio must not pull in transport or async runtime crates.
    if let Some(audio_deps) = deps_by_pkg.get("rc-audio") {
        for forbidden in ["iroh", "tokio", "noq-proto"] {
            assert!(
                !audio_deps.contains(forbidden),
                "rc-audio must not depend on `{forbidden}` (deps: {audio_deps:?})"
            );
        }
    }

    // L2: rc-node and rc-viewer must remain mutually independent.
    if let (Some(node_deps), Some(viewer_deps)) =
        (deps_by_pkg.get("rc-node"), deps_by_pkg.get("rc-viewer"))
    {
        assert!(
            !node_deps.contains("rc-viewer"),
            "rc-node must not depend on rc-viewer"
        );
        assert!(
            !viewer_deps.contains("rc-node"),
            "rc-viewer must not depend on rc-node"
        );
    }

    // L3: Once rc-viewer exists (Batch 3), rc-ios must not depend on rc-android.
    if deps_by_pkg.contains_key("rc-viewer") {
        if let Some(ios_deps) = deps_by_pkg.get("rc-ios") {
            assert!(
                !ios_deps.contains("rc-android"),
                "rc-ios must not depend on rc-android once rc-viewer is extracted"
            );
        }
    }
}
