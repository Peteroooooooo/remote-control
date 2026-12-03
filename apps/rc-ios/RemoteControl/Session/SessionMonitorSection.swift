import SwiftUI

/// Monitor selection and lifecycle commands shared by fullscreen and the hub.
struct SessionMonitorSection: View {
    @ObservedObject var model: AppModel
    var onSelect: () -> Void = {}
    let onCreate: () -> Void

    @State private var pendingRemoval: MonitorInfo?

    var body: some View {
        Section("显示器") {
            ForEach(model.monitors) { monitor in
                HStack {
                    Button {
                        model.selectMonitor(monitor.index)
                        onSelect()
                    } label: {
                        VStack(alignment: .leading) {
                            Label(monitor.title, systemImage: monitor.isVirtual ? "display.2" : "display")
                            Text(monitor.detail)
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.borderless)
                    .accessibilityAddTraits(monitor.index == model.currentMonitor ? .isSelected : [])
                    if monitor.index == model.currentMonitor {
                        Image(systemName: "checkmark").accessibilityHidden(true)
                    }
                    if monitor.isVirtual && !monitor.displayID.isEmpty {
                        Button(role: .destructive) { pendingRemoval = monitor } label: {
                            Label("关闭 \(monitor.title)", systemImage: "xmark.circle")
                                .labelStyle(.iconOnly)
                                .frame(minWidth: Theme.Size.hit, minHeight: Theme.Size.hit)
                        }
                        .buttonStyle(.borderless)
                    }
                }
            }
            Button(action: onCreate) {
                Label("新建虚拟屏", systemImage: "plus.rectangle")
            }
            .disabled(!model.canOpenVirtualDisplay)
            if model.virtualDisplayCount >= AppModel.maxVirtualDisplays {
                Text("已达到 \(AppModel.maxVirtualDisplays) 块虚拟屏的上限")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
            if let error = model.vdisplayError {
                Text(error).font(.footnote).foregroundStyle(.red)
            }
        }
        .confirmationDialog("关闭虚拟屏", isPresented: Binding(get: { pendingRemoval != nil }, set: { if !$0 { pendingRemoval = nil } }), titleVisibility: .visible, presenting: pendingRemoval) { monitor in
            Button("关闭 \(monitor.title)", role: .destructive) {
                if let current = model.monitors.first(where: { $0.displayID == monitor.displayID && $0.kind == monitor.kind }) {
                    model.closeVirtualDisplay(current)
                }
            }
            Button("取消", role: .cancel) {}
        } message: { monitor in
            Text(monitor.kind == .persistent ? "关闭常驻虚拟屏会同时删除电脑上保存的显示器配置。" : "该虚拟屏将从电脑上移除。")
        }
    }
}
