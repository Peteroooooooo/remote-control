import SwiftUI

/// Full-screen remote desktop with the floating toolbar, key bar and scroll wheel.
struct SessionView: View {
    @ObservedObject var model: AppModel
    @StateObject private var screen = ScreenController()
    @State private var keyBarOpen = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            RemoteScreen(model: model, controller: screen) { toggleKeyBar() }
                .ignoresSafeArea()

            // The animation is scoped to the overlay, so the wheel and toolbar are not faded.
            ZStack {
                if !isStreaming {
                    ConnectingOverlay(model: model)
                }
            }
            .animation(Theme.Motion.fade, value: isStreaming)

            VStack(alignment: .leading, spacing: Theme.Spacing.s) {
                // Toolbar and key bar share one glass container so they sample the same region;
                // the container spacing is below the stack spacing, so they stay separate at rest.
                GlassGroup(spacing: Theme.Spacing.s) {
                    VStack(spacing: Theme.Spacing.m) {
                        SessionToolbar(model: model, screen: screen, keyBarOpen: keyBarOpen) {
                            toggleKeyBar()
                        }
                        if keyBarOpen {
                            KeyBar(model: model) { closeKeyBar() }
                                .glassMaterializeTransition(fallback: keyBarFallbackTransition)
                        }
                    }
                }
                .frame(maxWidth: .infinity)

                // Stats chip stacks under whatever is open, so it never covers the key bar.
                if model.showStatsHud && model.phase == .connected {
                    StatsHud(stats: model.stats)
                        .allowsHitTesting(false)
                }
            }
            .padding(.top, Theme.Spacing.s)
            .padding(.horizontal, Theme.Spacing.m)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)

            if isStreaming {
                ScrollWheel(
                    onStart: { screen.prepareWheel() },
                    onStep: { delta, horizontal in model.bridge.wheel(delta, horizontal: horizontal) }
                )
                .frame(width: Theme.Size.wheel, height: Theme.Size.wheel)
                .padding(.trailing, Theme.Spacing.xl)
                .padding(.bottom, Theme.Spacing.xl)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
            }

            SessionToast(message: model.toast, clearsWheel: isStreaming)
        }
        .environment(\.colorScheme, .dark)
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .defersSystemGestures(on: .all)
    }

    /// True once the session is connected and the first video frame has arrived.
    private var isStreaming: Bool {
        model.phase == .connected && model.hasFirstFrame
    }

    /// Before iOS 26 the key bar slides down from the toolbar; under Reduce Motion it only fades.
    /// On iOS 26 the system materialize transition is used and adapts by itself.
    private var keyBarFallbackTransition: AnyTransition {
        reduceMotion ? AnyTransition.opacity : AnyTransition.move(edge: .top).combined(with: .opacity)
    }

    private var keyBarAnimation: Animation {
        reduceMotion ? Theme.Motion.fade : Theme.Motion.quick
    }

    private func toggleKeyBar() {
        if keyBarOpen {
            closeKeyBar()
        } else {
            withAnimation(keyBarAnimation) {
                keyBarOpen = true
            }
        }
    }

    private func closeKeyBar() {
        withAnimation(keyBarAnimation) {
            keyBarOpen = false
        }
        screen.focusScreen()
    }
}
