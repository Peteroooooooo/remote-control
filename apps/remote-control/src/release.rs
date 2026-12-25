pub const APP_VERSION: &str = env!("RC_APP_VERSION");

#[cfg(any(test, feature = "desktop"))]
pub const GITHUB_URL: &str = "https://github.com/YChen0317/rcY";

#[cfg(windows)]
pub const MANIFEST: &str = "latest.json";
#[cfg(target_os = "macos")]
pub const MANIFEST: &str = "latest-macos.json";
#[cfg(target_os = "linux")]
pub const MANIFEST: &str = "latest-linux.json";

#[cfg(any(test, feature = "desktop"))]
pub fn manifest_urls() -> Vec<String> {
    manifest_urls_for(MANIFEST)
}

#[cfg(any(test, feature = "desktop"))]
pub fn manifest_urls_for(manifest: &str) -> Vec<String> {
    const CNB_REPO: &str = "";
    const { assert!(CNB_REPO.is_empty(), "rcY must not inherit an upstream mirror") };
    vec![format!("{GITHUB_URL}/releases/latest/download/{manifest}")]
}

#[cfg(test)]
#[test]
fn manifest_urls_point_only_to_rcy_fork() {
    for manifest in ["latest.json", "latest-macos.json", "latest-linux.json"] {
        let urls = manifest_urls_for(manifest);
        assert_eq!(urls, [format!("https://github.com/YChen0317/rcY/releases/latest/download/{manifest}")]);
        for url in urls {
            assert!(!url.to_ascii_lowercase().contains("peteroooooooo"));
            assert!(!url.contains("cnb.cool"));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn linux_never_requests_desktop_manifests() {
    let urls = manifest_urls();
    assert!(!urls.is_empty());
    assert!(urls.iter().all(|url| url.ends_with("/latest-linux.json")));
}
