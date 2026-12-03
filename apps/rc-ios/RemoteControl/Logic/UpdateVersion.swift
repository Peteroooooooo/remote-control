import Foundation

struct AppReleaseInfo: Equatable, Sendable {
    var tag: String
    var version: String
    var notes: String
    var htmlURL: URL
}

enum AppUpdatePhase: Equatable, Sendable {
    case idle
    case checking
    case upToDate
    case available(AppReleaseInfo)
    case failed(String)
}

enum AppUpdateParseError: Error, Equatable {
    case invalidJSON
    case invalidCurrentVersion
}

enum AppUpdateParser {
    private struct Release: Decodable {
        let tagName: String
        let draft: Bool
        let body: String?
        let htmlURL: String?

        enum CodingKeys: String, CodingKey {
            case tagName = "tag_name", draft, body, htmlURL = "html_url"
        }
    }

    private static func components(_ version: String) -> [Substring]? {
        var base = version[...]
        if base.hasPrefix("ios-v") { base = base.dropFirst(5) }
        else if base.hasPrefix("v") { base = base.dropFirst() }
        let parts = base.prefix { $0 != "-" && $0 != "+" }
            .split(separator: ".", omittingEmptySubsequences: false)
        guard !parts.isEmpty, parts.allSatisfy({ !$0.isEmpty && $0.utf8.allSatisfy { (48...57).contains($0) } })
        else { return nil }
        return parts.map { $0.drop(while: { $0 == "0" }) }
    }

    static func compareVersions(_ lhs: String, _ rhs: String) -> Int {
        let left = components(lhs) ?? [], right = components(rhs) ?? []
        for i in 0..<max(left.count, right.count) {
            let a: Substring = i < left.count ? left[i] : ""
            let b: Substring = i < right.count ? right[i] : ""
            if a.count != b.count { return a.count < b.count ? -1 : 1 }
            if a != b { return a < b ? -1 : 1 }
        }
        return 0
    }

    static func latestIOSRelease(from releasesJSON: Data, currentVersion: String) -> Result<AppReleaseInfo?, AppUpdateParseError> {
        guard let releases = try? JSONDecoder().decode([Release].self, from: releasesJSON) else {
            return .failure(.invalidJSON)
        }
        guard components(currentVersion) != nil else { return .failure(.invalidCurrentVersion) }
        var latest: AppReleaseInfo?
        for release in releases where !release.draft && release.tagName.hasPrefix("ios-v") {
            guard components(release.tagName) != nil else { continue }
            let version = String(release.tagName.dropFirst(5))
            let order = compareVersions(version, currentVersion)
            let finalAfterPreview = order == 0 && isPrerelease(currentVersion) && !isPrerelease(version)
            guard order > 0 || finalAfterPreview,
                  let rawURL = release.htmlURL, let url = URL(string: rawURL),
                  url.scheme == "https", url.host != nil else { continue }
            let candidate = AppReleaseInfo(tag: release.tagName, version: version,
                                           notes: release.body ?? "", htmlURL: url)
            latest = preferredRelease(latest, candidate)
        }
        return .success(latest)
    }

    /// Versions compare by numeric base. If both are newer than the installed version,
    /// prefer a final release over a prerelease with the same base.
    static func preferredRelease(_ current: AppReleaseInfo?, _ candidate: AppReleaseInfo) -> AppReleaseInfo {
        guard let current else { return candidate }
        let order = compareVersions(candidate.version, current.version)
        if order != 0 { return order > 0 ? candidate : current }
        return isPrerelease(current.version) && !isPrerelease(candidate.version) ? candidate : current
    }

    private static func isPrerelease(_ version: String) -> Bool {
        let base = version.hasPrefix("ios-v") ? version.dropFirst(5) : version[...]
        return base.prefix { $0 != "+" }.contains("-")
    }
}
