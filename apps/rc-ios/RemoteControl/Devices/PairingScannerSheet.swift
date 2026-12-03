import AVFoundation
import SwiftUI

struct PairingScannerSheet: View {
    private enum CameraState { case starting, scanning, interrupted, failed }

    let onCode: (String) -> Void
    let openSettings: () -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var permission = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var cameraState: CameraState = .starting
    @State private var unrelated = false
    @State private var torchAvailable = false
    @State private var torchActive = false
    @State private var torchCommand = 0
    @State private var closing = false

    var body: some View {
        NavigationStack {
            VStack(spacing: Theme.Spacing.l) {
                if permission == .authorized && cameraState != .failed && phase == .active && !closing {
                    scanner
                } else if permission == .denied {
                    Text("未获准使用相机。你可以在设置中允许访问，或返回粘贴连接码。")
                    Button("前往设置", action: openSettings)
                } else if permission == .restricted || cameraState == .failed {
                    Text("相机不可用。你可以返回粘贴连接码。")
                    if cameraState == .failed { Button("重试", action: resetCaptureState) }
                } else if !closing {
                    ProgressView("正在打开相机")
                }
            }
            .multilineTextAlignment(.center)
            .padding(.horizontal, Theme.Spacing.l)
            .navigationTitle("扫描二维码")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("返回", action: close) } }
            .onChange(of: phase) { next in
                if next != .active && cameraState != .failed { resetCaptureState() }
            }
            .task(id: phase) {
                guard phase == .active else { return }
                var status = AVCaptureDevice.authorizationStatus(for: .video)
                if status == .notDetermined {
                    _ = await AVCaptureDevice.requestAccess(for: .video)
                    status = AVCaptureDevice.authorizationStatus(for: .video)
                }
                guard !Task.isCancelled else { return }
                permission = status
            }
        }
        .presentationDetents([.large])
    }

    private var scanner: some View {
        VStack(spacing: Theme.Spacing.m) {
            PairingCamera(torchCommand: torchCommand, onEvent: receive)
                .accessibilityHidden(true)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .bottomTrailing) {
                    if torchAvailable && cameraState == .scanning {
                        Button { torchCommand &+= 1 } label: {
                            Label(torchActive ? "关闭手电筒" : "打开手电筒",
                                  systemImage: torchActive ? "flashlight.on.fill" : "flashlight.off.fill")
                                .labelStyle(.iconOnly)
                                .frame(width: Theme.Size.hit, height: Theme.Size.hit)
                                .foregroundStyle(.white)
                                .background(.black.opacity(0.65), in: Circle())
                        }
                        .padding(Theme.Spacing.m)
                    }
                }
                .overlay {
                    if cameraState == .starting {
                        ProgressView().tint(.white).allowsHitTesting(false)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.inner))
            Text(scannerHint).padding(.bottom, Theme.Spacing.m)
        }
    }

    private var scannerHint: String {
        if cameraState == .interrupted { return "相机暂时不可用，恢复后会继续扫描。" }
        if unrelated { return "这不是连接码或中转码，请扫描电脑上的配对二维码。" }
        return "将电脑上的配对二维码放入框内。"
    }

    private func receive(_ event: PairingCaptureService.Event) {
        guard !closing, phase == .active else { return }
        switch event {
        case .ready:
            cameraState = .scanning
        case .interrupted:
            cameraState = .interrupted
        case .torch(let available, let active):
            torchAvailable = available
            torchActive = active
        case .scan(.unrelated):
            unrelated = true
        case .scan(.code(let code)):
            closing = true
            UINotificationFeedbackGenerator().notificationOccurred(.success)
            onCode(code)
        case .failed:
            cameraState = .failed
        }
    }

    private func resetCaptureState() {
        cameraState = .starting
        unrelated = false
        torchAvailable = false
        torchActive = false
    }

    private func close() {
        closing = true
        dismiss()
    }
}
