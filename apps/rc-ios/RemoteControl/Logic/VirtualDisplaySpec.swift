/// Dimensions sent to the Windows virtual-display driver.
struct VirtualDisplaySpec: Equatable {
    var width: Int = 1920
    var height: Int = 1080
    var hz: Int = 60

    /// Match the host's validation in either orientation.
    var isValid: Bool {
        (1280...3840).contains(max(width, height)) &&
            (720...2160).contains(min(width, height)) && (60...240).contains(hz)
    }

    /// The driver uses even dimensions; do not swap or landscape-lock the user's custom size.
    var evenDimensions: Self { Self(width: width & ~1, height: height & ~1, hz: hz) }

    /// Match upstream's follow-controller size: native landscape dimensions, bounded by the driver.
    static func followingController(width: Int, height: Int, hz: Int) -> Self {
        let long = max(width, height)
        let short = min(width, height)
        let refresh = min(max(hz, 60), 240)
        guard long >= 640, short >= 480 else { return Self(hz: refresh) }
        return Self(width: min(max(long, 1280), 3840), height: min(max(short, 720), 2160), hz: refresh).evenDimensions
    }
}

struct ExclusiveDisplayPrompt: Equatable {
    enum Reason: Hashable { case resolution, refresh }
    let reason: Reason
    let targetSpec: VirtualDisplaySpec
    let monitorID: String
}

struct ExclusiveDisplayTrigger {
    static func permitsExclusiveDisplay(supported: Bool, privacyAllowed: Bool, stateAllowed: Bool?) -> Bool {
        supported && privacyAllowed && (stateAllowed ?? true)
    }

    private(set) var dismissedReasons: Set<ExclusiveDisplayPrompt.Reason> = []

    mutating func dismiss(_ reason: ExclusiveDisplayPrompt.Reason) { dismissedReasons.insert(reason) }

    func prompt(reason: ExclusiveDisplayPrompt.Reason, controller: VirtualDisplaySpec,
                selectedFps: Int, monitor: MonitorInfo?, supported: Bool, privacyAllowed: Bool,
                readOnly: Bool, privacyOn: Bool, exclusiveOn: Bool) -> ExclusiveDisplayPrompt? {
        guard supported, privacyAllowed, !readOnly, !privacyOn, !exclusiveOn,
              !dismissedReasons.contains(reason), let monitor, !monitor.isVirtual,
              monitor.width > 0, monitor.height > 0 else { return nil }
        var target = controller
        switch reason {
        case .resolution:
            guard monitor.width != target.width || monitor.height != target.height else { return nil }
        case .refresh:
            guard monitor.hz > 0, selectedFps > monitor.hz else { return nil }
            target.hz = min(max(selectedFps, 60), 240)
            guard target.hz > monitor.hz else { return nil }
        }
        return ExclusiveDisplayPrompt(reason: reason, targetSpec: target, monitorID: monitor.id)
    }
}
