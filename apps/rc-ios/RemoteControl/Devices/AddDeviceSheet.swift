import SwiftUI
import UIKit

/// Scan or paste a connection code (rc1…) or a self-hosted relay code (rcr1…).
struct AddDeviceSheet: View {
    @ObservedObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var code = ""
    @State private var showScanner = false

    private var isCodeEmpty: Bool {
        code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Button { showScanner = true } label: {
                        Label("扫描二维码", systemImage: "qrcode.viewfinder")
                    }
                    .disabled(model.pasteBusy || model.pasteFeedback?.ok == true)
                    TextField("粘贴 rc1… 连接码或 rcr1… 中转码", text: $code, axis: .vertical)
                        .lineLimit(3...6)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .font(.system(.body, design: .monospaced))
                    PasteButton(payloadType: String.self) { strings in
                        guard let first = strings.first else { return }
                        DispatchQueue.main.async { code = first }
                    }
                    .labelStyle(.titleAndIcon)
                } footer: {
                    Text("扫描电脑显示的二维码，或粘贴电脑复制的连接码，再点「添加」。自建中转码添加后，同一中转下的电脑都能连。")
                }
                if let feedback = model.pasteFeedback {
                    Section {
                        PasteFeedbackRow(feedback: feedback)
                    }
                }
            }
            .navigationTitle("添加电脑或中转")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭", action: close)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if model.pasteBusy {
                        ProgressView()
                            .accessibilityLabel("正在添加")
                    } else {
                        Button("添加", action: add)
                            .disabled(isCodeEmpty)
                    }
                }
            }
            .sheet(isPresented: $showScanner) {
                PairingScannerSheet(onCode: { scanned in
                    code = scanned
                    model.beginPasteSession()
                    showScanner = false
                }, openSettings: model.openAppSettings)
            }
            // A late result from a paste made in an earlier sheet must not land here.
            .onAppear { model.beginPasteSession() }
            // One-parameter onChange: the iOS 17 variants are unavailable on the iOS 16 target.
            .onChange(of: model.pasteFeedback) { feedback in
                guard let feedback else { return }
                UIAccessibility.post(notification: .announcement, argument: feedback.message)
            }
            .task(id: model.pasteFeedback) {
                guard model.pasteFeedback?.ok == true else { return }
                // Cancel a pending auto-dismiss if the user adds another code or closes the sheet.
                do {
                    try await Task.sleep(nanoseconds: UIAccessibility.isVoiceOverRunning ? 3_000_000_000 : 800_000_000)
                } catch { return }
                guard !Task.isCancelled else { return }
                dismiss()
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func add() { model.pasteCode(code) }
    private func close() { dismiss() }
}
