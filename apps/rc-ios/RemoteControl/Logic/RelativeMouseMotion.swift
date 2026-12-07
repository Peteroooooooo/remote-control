/// GCMouse 的 Y 轴向上，Windows 的 Y 轴向下。保留不足一个单位的位移，避免慢移时丢步。
struct RelativeMouseMotion {
    private var x = 0.0
    private var y = 0.0

    mutating func consume(dx: Float, dy: Float) -> (x: Int, y: Int) {
        consumeDouble(dx: Double(dx), dy: Double(dy))
    }

    // iPadOS 第一轴为纵滚（向上为负），第二轴为横滚（向右为正）。
    // 先转为 Double 再乘 120，避免极端 Float 乘法先溢出成 infinity 而丢步。
    mutating func wheel(first: Float, second: Float) -> (horizontal: Int, vertical: Int) {
        guard first.isFinite, second.isFinite else { return (0, 0) }
        let step = consumeDouble(dx: Double(second) * 120.0, dy: Double(first) * 120.0)
        return (step.x, step.y)
    }

    private mutating func consumeDouble(dx: Double, dy: Double) -> (x: Int, y: Int) {
        guard dx.isFinite, dy.isFinite else { return (0, 0) }
        let px = Self.take(dx, remainder: &x)
        let py = Self.take(-dy, remainder: &y)
        return (px, py)
    }

    private static func take(_ value: Double, remainder: inout Double) -> Int {
        let total = value + remainder
        let whole = total.rounded(.towardZero)
        remainder = total - whole
        return Int(min(max(whole, Double(Int16.min)), Double(Int16.max)))
    }
}
