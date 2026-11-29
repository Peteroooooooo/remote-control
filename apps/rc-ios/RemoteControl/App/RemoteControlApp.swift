import SwiftUI

@main
struct RemoteControlApp: App {
    @StateObject private var model = AppModel()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            ZStack {
                switch model.layer {
                case .devices:
                    DevicesView(model: model)
                        .transition(.opacity)
                case .session:
                    SessionView(model: model)
                        .transition(.opacity)
                }
            }
            .animation(Theme.Motion.fade, value: model.layer)
            .onAppear { model.start() }
        }
        .onChange(of: scenePhase) { phase in
            switch phase {
            case .active: model.didBecomeActive()
            case .background: model.didEnterBackground()
            default: break
            }
        }
    }
}
