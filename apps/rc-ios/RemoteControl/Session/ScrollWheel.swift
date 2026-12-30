import SwiftUI
import UIKit

/// Shared dark backdrop for the scroll wheel and pan joystick.
struct WheelGlassDisc: View {
    let dragging: Bool
    @AppStorage(GlassBlur.storageKey) private var glassBlur = GlassBlur.defaultValue
    @Environment(\.accessibilityShowButtonShapes) private var showButtonShapes

    private static let fill = LinearGradient(colors: [
        Color(red: 76.0 / 255.0, green: 80.0 / 255.0, blue: 94.0 / 255.0).opacity(92.0 / 255.0),
        Color(red: 43.0 / 255.0, green: 46.0 / 255.0, blue: 56.0 / 255.0).opacity(74.0 / 255.0)
    ], startPoint: .top, endPoint: .bottom)
    private static let sheen = LinearGradient(stops: [
        .init(color: .white.opacity(34.0 / 255.0), location: 0),
        .init(color: .clear, location: 0.26)
    ], startPoint: .top, endPoint: .bottom)
    private static let rim = LinearGradient(stops: [
        .init(color: .white.opacity(92.0 / 255.0), location: 0),
        .init(color: .white.opacity(30.0 / 255.0), location: 0.35),
        .init(color: .white.opacity(13.0 / 255.0), location: 0.65),
        .init(color: .white.opacity(43.0 / 255.0), location: 1)
    ], startPoint: .topLeading, endPoint: .bottomTrailing)
    private static let raisedRim = LinearGradient(
        colors: [.white.opacity(0.75), .white.opacity(0.55)],
        startPoint: .topLeading, endPoint: .bottomTrailing
    )

    var body: some View {
        ZStack {
            ContinuousGlassBlur(blur: glassBlur, style: .systemUltraThinMaterialDark)
                .clipShape(Circle())
            Circle().fill(Self.fill)
            Circle().fill(Self.sheen)
            Circle().strokeBorder(dragging || showButtonShapes ? Self.raisedRim : Self.rim, lineWidth: 0.85)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Bottom-right four-way wheel: a tap is one notch, holding scrolls at a steady speed,
/// and long-pressing the center hub drags the wheel smoothly anywhere on screen.
struct ScrollWheel: View {
    var hapticLevel: HapticLevel = .medium
    var isDragging: Bool = false
    let onStart: () -> Void
    let onStep: (_ delta: Int, _ horizontal: Bool) -> Void
    var onCenterDragStart: ((CGPoint) -> Void)? = nil
    var onCenterDrag: ((CGPoint) -> Void)? = nil
    var onCenterDragEnd: (() -> Void)? = nil

    private enum Dir: CaseIterable {
        case up, down, left, right

        var symbol: String {
            switch self {
            case .up: return "chevron.up"
            case .down: return "chevron.down"
            case .left: return "chevron.left"
            case .right: return "chevron.right"
            }
        }

        /// Clockwise angle from the trailing edge, as SwiftUI rotates.
        var degrees: Double {
            switch self {
            case .right: return 0
            case .down: return 90
            case .left: return 180
            case .up: return 270
            }
        }

        /// Where the chevron sits for a wheel of `size`.
        func offset(size: CGFloat) -> CGSize {
            let r = size * ScrollWheel.arrowRatio
            switch self {
            case .up: return CGSize(width: 0, height: -r)
            case .down: return CGSize(width: 0, height: r)
            case .left: return CGSize(width: -r, height: 0)
            case .right: return CGSize(width: r, height: 0)
            }
        }
    }

    private enum GestureMode {
        case idle
        case scrolling
        case hubPending(startGlobal: CGPoint)
        case hubDragging
        case ignored
    }

    @State private var dir: Dir?
    @State private var repeater = WheelRepeater()
    @State private var gestureMode: GestureMode = .idle
    @State private var hubHoldWork: DispatchWorkItem?
    @State private var lastHubGlobalPos: CGPoint = .zero
    /// Resets when the drag ends or the system cancels it; `onEnded` is skipped on cancel.
    @GestureState private var touching = false

    /// Inner ring diameter as a fraction of the wheel.
    private static let hubRatio: CGFloat = 0.45
    /// Chevron distance from the centre as a fraction of the wheel.
    fileprivate static let arrowRatio: CGFloat = 0.36
    /// Share of the circle the active-direction highlight covers (one quadrant minus a gap).
    private static let arcSpan: CGFloat = 0.22
    /// Width of the solid accent arc on the rim of the active direction.
    private static let rimWidth: CGFloat = 3
    /// Long-press threshold on the center hub before drag-to-reposition activates (1s).
    private static let hubHoldDuration: TimeInterval = 1.0
    /// Movement slop during center-hub long-press wait (matches Android 10dp).
    private static let hubDragSlop: CGFloat = 10

    var body: some View {
        GeometryReader { geo in
            let size = min(geo.size.width, geo.size.height)
            let globalFrame = geo.frame(in: .global)
            face(size: size)
                .frame(width: size, height: size)
                .scaleEffect(isDragging ? 1.06 : 1.0)
                .animation(Theme.Motion.quick, value: isDragging)
                .contentShape(Circle())
                .gesture(drag(size: size, globalFrame: globalFrame))
        }
        // A drag cancelled by the system never calls onEnded: stop the repeat timer and drag state here.
        .onChange(of: touching) { down in
            if !down { endGesture() }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIApplication.didEnterBackgroundNotification)) { _ in
            endGesture()
        }
        // Removal ends the drag without onEnded as well.
        .onDisappear { endGesture() }
        .accessibilityElement(children: .ignore)
        .environment(\.colorScheme, .dark)
        .accessibilityLabel("滚轮")
        .accessibilityHint("按住方向键滚动，按住中心1秒可拖动位置；使用旁白时上下轻扫，或在操作菜单中选择方向")
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: stepOnce(120, horizontal: false)   // swipe up = scroll up
            case .decrement: stepOnce(-120, horizontal: false)  // swipe down = scroll down
            @unknown default: break
            }
        }
        .accessibilityAction(named: "向上滚动") { stepOnce(120, horizontal: false) }
        .accessibilityAction(named: "向下滚动") { stepOnce(-120, horizontal: false) }
        .accessibilityAction(named: "向左滚动") { stepOnce(-120, horizontal: true) }
        .accessibilityAction(named: "向右滚动") { stepOnce(120, horizontal: true) }
    }

    private func face(size: CGFloat) -> some View {
        ZStack {
            WheelGlassDisc(dragging: isDragging)
            ForEach(Dir.allCases, id: \.self) { d in
                highlight(d, size: size)
            }
            Circle()
                .stroke(Color.white.opacity(isDragging ? 0.45 : 0.24), lineWidth: 1)
                .frame(width: size * Self.hubRatio, height: size * Self.hubRatio)
            ForEach(Dir.allCases, id: \.self) { d in
                arrow(d, size: size)
            }
        }
        .animation(Theme.Motion.fade, value: dir)
    }

    /// Accent wedge between the inner ring and the rim, plus a solid arc on the rim. It is a
    /// fill on top of the glass; only this fill fades, never the glass.
    private func highlight(_ d: Dir, size: CGFloat) -> some View {
        let band = size * (1 - Self.hubRatio) / 2
        let rimDiameter = size - Self.rimWidth * 2
        let rotation = Angle.degrees(d.degrees - Double(Self.arcSpan) * 180)
        return ZStack {
            Circle()
                .trim(from: 0, to: Self.arcSpan)
                .stroke(Color.accentColor.opacity(0.3), lineWidth: band)
                .frame(width: size - band, height: size - band)
            Circle()
                .trim(from: 0, to: Self.arcSpan)
                .stroke(Color.accentColor, style: StrokeStyle(lineWidth: Self.rimWidth, lineCap: .round))
                .frame(width: rimDiameter, height: rimDiameter)
        }
        .rotationEffect(rotation)
        .opacity(dir == d ? 1 : 0)
        .accessibilityHidden(true)
    }

    private func arrow(_ d: Dir, size: CGFloat) -> some View {
        Image(systemName: d.symbol)
            .font(.system(size: 13, weight: .bold))
            .foregroundStyle(dir == d ? Color.accentColor : Color.white.opacity(0.85))
            .offset(d.offset(size: size))
    }

    private func drag(size: CGFloat, globalFrame: CGRect) -> some Gesture {
        DragGesture(minimumDistance: 0, coordinateSpace: .global)
            .updating($touching) { _, state, _ in state = true }
            .onChanged { v in
                let local = CGPoint(x: v.location.x - globalFrame.minX, y: v.location.y - globalFrame.minY)
                switch gestureMode {
                case .idle:
                    if let next = resolve(local, size: size) {
                        gestureMode = .scrolling
                        change(to: next)
                    } else {
                        let dx = local.x - size / 2
                        let dy = local.y - size / 2
                        let dist = hypot(dx, dy)
                        let innerR = (size / 2) * Self.hubRatio
                        if dist <= innerR * 0.92, onCenterDrag != nil {
                            gestureMode = .hubPending(startGlobal: v.location)
                            lastHubGlobalPos = v.location
                            scheduleHubHold()
                        } else {
                            gestureMode = .ignored
                        }
                    }
                case .scrolling:
                    let next = resolve(local, size: size)
                    if next != dir { change(to: next) }
                case .hubPending(let startGlobal):
                    lastHubGlobalPos = v.location
                    if hypot(v.location.x - startGlobal.x, v.location.y - startGlobal.y) > Self.hubDragSlop {
                        hubHoldWork?.cancel()
                        hubHoldWork = nil
                        gestureMode = .ignored
                    }
                case .hubDragging:
                    onCenterDrag?(v.location)
                case .ignored:
                    break
                }
            }
            .onEnded { _ in endGesture() }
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
        if dir != nil {
            change(to: nil)
        }
        gestureMode = .idle
    }

    private func resolve(_ p: CGPoint, size: CGFloat) -> Dir? {
        let dx = p.x - size / 2, dy = p.y - size / 2
        let d = hypot(dx, dy)
        let outer = size / 2
        if d < outer * 0.45 * 0.6 || d > outer * 1.18 { return nil }
        if abs(dy) >= abs(dx) { return dy < 0 ? .up : .down }
        return dx < 0 ? .left : .right
    }

    private func change(to next: Dir?) {
        repeater.stop()
        let wasIdle = dir == nil
        dir = next
        guard let next else { return }
        if wasIdle { onStart() }
        playFeedbackHaptic(level: hapticLevel, style: .light)
        let step = onStep
        let (delta, horizontal): (Int, Bool)
        switch next {
        case .up: (delta, horizontal) = (120, false)
        case .down: (delta, horizontal) = (-120, false)
        case .left: (delta, horizontal) = (-120, true)
        case .right: (delta, horizontal) = (120, true)
        }
        repeater.start { step(delta, horizontal) }
    }

    /// One notch for assistive technologies (VoiceOver, Switch Control, Voice Control),
    /// using the same callbacks and deltas as a tap on the wheel.
    private func stepOnce(_ delta: Int, horizontal: Bool) {
        onStart()
        playFeedbackHaptic(level: hapticLevel, style: .light)
        onStep(delta, horizontal)
    }
}
