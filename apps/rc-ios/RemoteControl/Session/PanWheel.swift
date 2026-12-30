import QuartzCore
import SwiftUI
import UIKit

/// Bottom-left stick shown while the picture is zoomed in: push it to slide the picture
/// (Android's VirtualPanJoystick). In trackpad mode the cursor keeps its place on this screen
/// while the desktop slides under it; in direct mode only the view moves.
struct PanWheel: View {
    var hapticLevel: HapticLevel = .medium
    var isDragging: Bool = false
    let onPan: (_ nx: CGFloat, _ ny: CGFloat, _ dt: CGFloat) -> Void
    let onEnd: () -> Void
    var onCenterDragStart: ((CGPoint) -> Void)? = nil
    var onCenterDrag: ((CGPoint) -> Void)? = nil
    var onCenterDragEnd: (() -> Void)? = nil

    private enum GestureMode {
        case idle
        case panning
        case hubPending(startGlobal: CGPoint)
        case hubDragging
    }

    @State private var knob = CGSize.zero
    @State private var driver = PanDriver()
    @State private var gestureMode: GestureMode = .idle
    @State private var hubHoldWork: DispatchWorkItem?
    @State private var lastHubGlobalPos: CGPoint = .zero
    /// Resets when the drag ends or the system cancels it.
    @GestureState private var dragging = false

    /// Knob diameter as a fraction of the wheel.
    private static let knobRatio: CGFloat = 0.42
    /// Long-press threshold on the center knob before drag-to-reposition activates (1s).
    private static let hubHoldDuration: TimeInterval = 1.0
    /// Movement slop during center-knob long-press wait (matches Android 10dp).
    private static let hubDragSlop: CGFloat = 10

    var body: some View {
        GeometryReader { geo in
            let size = min(geo.size.width, geo.size.height)
            let globalFrame = geo.frame(in: .global)
            let travel = (size - size * Self.knobRatio) / 2
            ZStack {
                WheelGlassDisc(dragging: dragging || isDragging)
                Circle()
                    .fill(Color.white.opacity(0.85))
                    .frame(width: size * Self.knobRatio, height: size * Self.knobRatio)
                    .offset(knob)
            }
            .frame(width: size, height: size)
            .scaleEffect(isDragging ? 1.06 : 1.0)
            .animation(Theme.Motion.quick, value: isDragging)
            .contentShape(Circle())
            .gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .global)
                    .updating($dragging) { _, state, _ in state = true }
                    .onChanged { v in
                        let local = CGPoint(x: v.location.x - globalFrame.minX, y: v.location.y - globalFrame.minY)
                        switch gestureMode {
                        case .idle:
                            let dx = local.x - size / 2
                            let dy = local.y - size / 2
                            let dist = hypot(dx, dy)
                            let hitR = (size / 2) * Self.knobRatio
                            if dist <= hitR, onCenterDrag != nil {
                                gestureMode = .hubPending(startGlobal: v.location)
                                lastHubGlobalPos = v.location
                                scheduleHubHold()
                            } else {
                                gestureMode = .panning
                                updatePan(local: local, size: size, travel: travel)
                            }
                        case .panning:
                            updatePan(local: local, size: size, travel: travel)
                        case .hubPending(let startGlobal):
                            lastHubGlobalPos = v.location
                            if hypot(v.location.x - startGlobal.x, v.location.y - startGlobal.y) > Self.hubDragSlop {
                                hubHoldWork?.cancel()
                                hubHoldWork = nil
                                gestureMode = .panning
                                updatePan(local: local, size: size, travel: travel)
                            }
                        case .hubDragging:
                            onCenterDrag?(v.location)
                        }
                    }
                    .onEnded { _ in
                        endGesture()
                    }
            )
        }
        .onChange(of: dragging) { active in
            if !active { endGesture() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in
            endGesture()
        }
        .onDisappear { endGesture() }
        .accessibilityElement(children: .ignore)
        .environment(\.colorScheme, .dark)
        .accessibilityLabel("移动轮盘")
        .accessibilityHint("拖动平移放大后的画面，按住中心1秒可拖动位置；使用旁白时可在操作菜单中选择方向")
        .accessibilityAction(named: "视野上移") { nudge(0, -1) }
        .accessibilityAction(named: "视野下移") { nudge(0, 1) }
        .accessibilityAction(named: "视野左移") { nudge(-1, 0) }
        .accessibilityAction(named: "视野右移") { nudge(1, 0) }
    }

    private func updatePan(local: CGPoint, size: CGFloat, travel: CGFloat) {
        if !driver.isRunning {
            playFeedbackHaptic(level: hapticLevel, style: .light)
        }
        let dx = local.x - size / 2
        let dy = local.y - size / 2
        let len = hypot(dx, dy)
        let k = len > travel ? travel / max(len, 0.01) : 1
        knob = CGSize(width: dx * k, height: dy * k)
        let nx = travel > 0 ? knob.width / travel : 0
        let ny = travel > 0 ? knob.height / travel : 0
        driver.update(nx: nx, ny: ny, step: onPan)
    }

    private func scheduleHubHold() {
        hubHoldWork?.cancel()
        let work = DispatchWorkItem {
            guard case .hubPending = gestureMode else { return }
            hubHoldWork = nil
            gestureMode = .hubDragging
            playFeedbackHaptic(level: hapticLevel, style: .medium)
            onCenterDragStart?(lastHubGlobalPos)
        }
        hubHoldWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.hubHoldDuration, execute: work)
    }

    private func endGesture() {
        hubHoldWork?.cancel()
        hubHoldWork = nil
        if case .hubDragging = gestureMode {
            onCenterDragEnd?()
        }
        gestureMode = .idle
        release()
    }

    private func release() {
        guard driver.isRunning else { return }
        driver.stop()
        withAnimation(Theme.Motion.quick) { knob = .zero }
        onEnd()
    }

    /// A quarter-second push, for assistive technologies.
    private func nudge(_ nx: CGFloat, _ ny: CGFloat) {
        playFeedbackHaptic(level: hapticLevel, style: .light)
        onPan(nx, ny, 0.25)
        onEnd()
    }
}

/// Calls the pan step every frame while the stick is pushed. Same response as Android: a 6 %
/// dead zone, then speed grows with the push to the power 1.4 for fine positioning.
final class PanDriver: NSObject {
    private var link: CADisplayLink?
    private var nx: CGFloat = 0
    private var ny: CGFloat = 0
    private var last: CFTimeInterval = 0
    private var step: (CGFloat, CGFloat, CGFloat) -> Void = { _, _, _ in }

    private static let deadzone: CGFloat = 0.06

    func update(nx: CGFloat, ny: CGFloat, step: @escaping (CGFloat, CGFloat, CGFloat) -> Void) {
        let mag = hypot(nx, ny)
        var k: CGFloat = 0
        if mag > Self.deadzone {
            let remapped = min(max((mag - Self.deadzone) / (1 - Self.deadzone), 0), 1)
            k = pow(remapped, 1.4) / mag
        }
        self.nx = nx * k
        self.ny = ny * k
        self.step = step
        if link == nil {
            last = CACurrentMediaTime()
            let l = CADisplayLink(target: self, selector: #selector(tick))
            l.add(to: .main, forMode: .common)
            link = l
        }
    }

    var isRunning: Bool { link != nil }

    func stop() {
        link?.invalidate()
        link = nil
        nx = 0
        ny = 0
    }

    @objc private func tick() {
        let now = CACurrentMediaTime()
        let dt = CGFloat(min(max(now - last, 0), 0.05))
        last = now
        if nx != 0 || ny != 0 { step(nx, ny, dt) }
    }
}
