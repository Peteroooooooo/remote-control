import SwiftUI

/// Device name, connection preferences and app info.
struct SettingsSheet: View {
    @ObservedObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var saved = false

    private var relayOnlyBinding: Binding<Bool> {
        Binding(get: { model.relayOnly }, set: { model.setRelayOnly($0) })
    }

    private var touchModeBinding: Binding<TouchMode> {
        Binding(get: { model.touchMode }, set: { model.setTouchMode($0) })
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent {
                        TextField(model.modelName, text: $name)
                            .multilineTextAlignment(.trailing)
                            .onSubmit(save)
                            .submitLabel(.done)
                    } label: {
                        Label("设备名称", systemImage: "ipad.and.iphone")
                    }
                } footer: {
                    Text(saved ? "✓ 已保存" : "电脑上看到的这台设备的名称，留空则使用设备型号")
                }

                Section("连接") {
                    Toggle(isOn: relayOnlyBinding) {
                        Label("只走中转", systemImage: "arrow.triangle.branch")
                    }
                    Picker(selection: touchModeBinding) {
                        Text("触控板").tag(TouchMode.trackpad)
                        Text("直触").tag(TouchMode.direct)
                    } label: {
                        Label("默认触控模式", systemImage: "hand.point.up.left")
                    }
                }

                Section("关于") {
                    LabeledContent {
                        Text(Self.version)
                    } label: {
                        Label("版本", systemImage: "info.circle")
                    }
                    if !model.localDeviceId.isEmpty {
                        LabeledContent {
                            Text(String(model.localDeviceId.prefix(10)))
                                .font(.system(.body, design: .monospaced))
                                .textSelection(.enabled)
                        } label: {
                            Label("本机 ID", systemImage: "number")
                        }
                    }
                }
            }
            .navigationTitle("设置")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成", action: saveAndClose)
                }
            }
            .onAppear { name = model.customName }
        }
    }

    private func save() {
        model.setDeviceName(name)
        saved = true
    }

    private func saveAndClose() {
        save()
        dismiss()
    }

    private static var version: String {
        let v = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "?"
        let b = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "?"
        return "\(v) (\(b))"
    }
}
