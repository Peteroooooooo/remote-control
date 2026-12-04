import UIKit

/// 两层描边在深浅桌面上都可见。轮廓只提示本地落点与倾角，不读取远端画笔大小。
@MainActor
final class PencilHoverIndicator {
    let layer = CALayer()

    init() {
        let path = CGPath(ellipseIn: CGRect(x: -8, y: -8, width: 16, height: 16), transform: nil)
        for (width, color) in [(CGFloat(3.5), UIColor.black), (CGFloat(1.5), UIColor.white)] {
            let ring = CAShapeLayer()
            ring.path = path
            ring.fillColor = nil
            ring.strokeColor = color.cgColor
            ring.lineWidth = width
            layer.addSublayer(ring)
        }
        layer.isHidden = true
    }

    func show(_ sample: PencilHoverSample) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.position = sample.point
        layer.setAffineTransform(CGAffineTransform(rotationAngle: sample.angle).scaledBy(x: 1, y: sample.aspect))
        layer.isHidden = false
        CATransaction.commit()
    }

    func hide() {
        guard !layer.isHidden else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.isHidden = true
        CATransaction.commit()
    }
}
