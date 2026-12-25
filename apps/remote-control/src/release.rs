pub const APP_VERSION: &str = env!("RC_APP_VERSION");

#[cfg(any(test, feature = "desktop"))]
pub const GITHUB_URL: &str = "https://github.com/YChen0317/rcY";

// release.yml only publishes latest.json. A macOS bundle or Linux
// package must never be handed to the in-place Windows updater.
#[cfg(any(test, feature = "desktop"))]
pub fn manifest_urls() -> Vec<String> {
    if cfg!(windows) { manifest_urls_for("latest.json") } else { Vec::new() }
}

#[cfg(any(test, feature = "desktop"))]
pub fn manifest_urls_for(manifest: &str) -> Vec<String> {
    vec![format!("{GITHUB_URL}/releases/latest/download/{manifest}")]
}

#[cfg(test)]
#[test]
fn only_windows_uses_the_published_executable_manifest() {
    let expected = ["https://github.com/YChen0317/rcY/releases/latest/download/latest.json"];
    assert_eq!(manifest_urls_for("latest.json"), expected);
    if cfg!(windows) {
        assert_eq!(manifest_urls(), expected);
    } else {
        assert!(manifest_urls().is_empty());
    }
}
