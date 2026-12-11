import SwiftUI

/// One computer in the device grid. Content layer: a solid surface card, no glass.
/// The header is the main button (connect, agree, or retry); the ellipsis menu and the
/// context menu hold the remaining device actions.
struct DeviceCard: View {
    let model: AppModel
    let device: DeviceItem

    @State private var renameOpen = false
    @State private var aliasDraft = ""

    /// Soft drop shadow under the card surface.
    private let shadowOpacity: Double = 0.07
    private let shadowRadius: CGFloat = 10
    private let shadowY: CGFloat = 3

    private var status: DeviceStatus { DeviceStatus(device: device) }

    private var cardShape: RoundedRectangle {
        RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Theme.Spacing.m) {
            HStack(spacing: Theme.Spacing.xxs) {
                Button(action: tap) {
                    DeviceCardHeader(status: status)
                }
                .buttonStyle(CardPressStyle())
                .disabled(status.tapAction == .nothing)
                .accessibilityLabel(status.accessibilityLabel)
                .accessibilityHint(status.accessibilityHint)

                Menu {
                    DeviceMenuItems(model: model, device: device, onRename: openRename)
                } label: {
                    Label("设备操作", systemImage: "ellipsis")
                        .labelStyle(.iconOnly)
                        .font(.body.bold())
                        .foregroundStyle(.secondary)
                        .frame(width: Theme.Size.hit, height: Theme.Size.hit)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(Text("\(device.displayName) 的设备操作"))
                .accessibilityInputLabels([Text("设备操作"), Text("\(device.displayName) 设备操作")])
            }

            if status.hasFooter {
                DeviceCardFooter(model: model, status: status)
            }
        }
        .padding(Theme.Spacing.l)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            cardShape
                .fill(Theme.Colors.surface)
                .shadow(color: Color.black.opacity(shadowOpacity), radius: shadowRadius, x: 0, y: shadowY)
        }
        .contentShape(.contextMenuPreview, cardShape)
        .contextMenu {
            DeviceMenuItems(model: model, device: device, onRename: openRename)
        }
        .alert(model.tr("修改备注名", "Rename Device"), isPresented: $renameOpen) {
            TextField(model.tr("备注名（留空恢复默认）", "Custom name (leave empty for default)"), text: $aliasDraft)
            Button(model.tr("保存", "Save")) {
                model.rename(device, alias: aliasDraft)
            }
            if !device.name.isEmpty {
                Button(model.tr("恢复默认名称", "Reset to Default")) {
                    model.rename(device, alias: "")
                }
            }
            Button(model.tr("取消", "Cancel"), role: .cancel) {}
        } message: {
            Text(model.tr("仅在本设备显示，不会修改电脑自身的设备名。", "Shown only on this device; does not change the computer's own name."))
        }
    }

    private func openRename() {
        aliasDraft = device.name
        renameOpen = true
    }

    private func tap() {
        switch status.tapAction {
        case .agree: model.agreeRemember(device)
        case .connect: model.connect(device)
        case .retry: model.retry(device)
        case .nothing: break
        }
    }
}
