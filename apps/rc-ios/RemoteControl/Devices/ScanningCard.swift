import SwiftUI

/// Empty state of the "可用电脑" section while the LAN scan has found nothing yet.
/// Content layer: a solid surface card.
struct ScanningCard: View {
    let hint: String
    let onAdd: () -> Void

    var body: some View {
        VStack(spacing: Theme.Spacing.m) {
            ProgressView()
                .controlSize(.large)
            Text("正在扫描局域网内的电脑…")
                .font(.headline)
            Text(hint)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            Button(action: onAdd) {
                Label("添加连接码", systemImage: "plus")
            }
            .buttonStyle(.bordered)
            .padding(.top, Theme.Spacing.xxs)
        }
        .multilineTextAlignment(.center)
        .padding(.vertical, Theme.Spacing.xxl)
        .padding(.horizontal, Theme.Spacing.xl)
        .frame(maxWidth: .infinity)
        .background(
            Theme.Colors.surface,
            in: RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
        )
    }
}
