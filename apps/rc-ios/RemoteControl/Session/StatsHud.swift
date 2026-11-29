import SwiftUI

/// Small live-stats chip under the toolbar: frame rate, round-trip time and connection path.
/// A dark fill rather than glass, since it is read-only status and never touched.
struct StatsHud: View {
    let stats: LiveStats

    var body: some View {
        Text(summary)
            .font(.caption.monospacedDigit())
            .foregroundStyle(.white)
            .padding(.horizontal, Theme.Spacing.s)
            .padding(.vertical, Theme.Spacing.xxs)
            .background(Color.black.opacity(0.55), in: Capsule())
            .accessibilityLabel(spokenSummary)
    }

    private var summary: String {
        var parts = ["\(stats.fps) fps", "\(stats.rttMs) ms"]
        if !stats.pathLabel.isEmpty { parts.append(stats.pathLabel) }
        return parts.joined(separator: " · ")
    }

    private var spokenSummary: String {
        var parts = ["帧率 \(stats.fps)", "延迟 \(stats.rttMs) 毫秒"]
        if !stats.pathLabel.isEmpty { parts.append(stats.pathLabel) }
        return parts.joined(separator: "，")
    }
}
