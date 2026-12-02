/// A controller-side switch stays blocked until the host reports the requested display.
struct MonitorSwitchGate {
    struct Target: Equatable {
        let index: Int
        let displayID: String

        init(_ monitor: MonitorInfo) {
            index = monitor.index
            displayID = monitor.displayID
        }

        func matches(_ monitor: MonitorInfo) -> Bool {
            // Indices may be renumbered when a display is added or closed.
            displayID.isEmpty ? index == monitor.index : displayID == monitor.displayID
        }
    }

    private(set) var target: Target?
    var isPending: Bool { target != nil }

    mutating func request(_ monitor: MonitorInfo) { target = Target(monitor) }

    mutating func confirm(_ reportedMonitor: MonitorInfo?) -> Bool {
        guard let target, let reportedMonitor, target.matches(reportedMonitor) else { return false }
        reset()
        return true
    }

    mutating func reset() { target = nil }
}
