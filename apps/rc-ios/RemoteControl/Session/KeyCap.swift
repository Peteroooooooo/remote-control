import SwiftUI

/// One key on the key bar. It sits on the glass panel, so it is a solid fill, never glass.
/// An armed one-shot modifier gets the accent fill, bold text and the selected trait.
struct KeyCap: View {
    let key: KeyBar.Key
    let armed: Bool
    let action: () -> Void

    /// Key cap corner radius; reads concentric inside the panel's inner radius.
    private static let radius: CGFloat = 10

    var body: some View {
        Button(action: action) {
            face
                .font(capFont)
                .frame(minWidth: Theme.Size.hit, minHeight: Theme.Size.hit)
                .padding(.horizontal, Theme.Spacing.s)
                .background(capFill, in: RoundedRectangle(cornerRadius: Self.radius, style: .continuous))
                .contentShape(RoundedRectangle(cornerRadius: Self.radius, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(key.spoken ?? key.label)
        .accessibilityHint(key.mod ? "单次修饰键：按下后再按一个键或输入字母，组合键发送后自动松开" : "")
        .accessibilityAddTraits(armed ? AccessibilityTraits.isSelected : AccessibilityTraits())
    }

    @ViewBuilder
    private var face: some View {
        if let symbol = key.symbol {
            Image(systemName: symbol)
        } else {
            Text(key.label)
        }
    }

    private var capFont: Font {
        armed ? Font.subheadline.bold() : Font.subheadline.weight(.medium)
    }

    private var capFill: Color {
        armed ? Theme.Colors.onGlassActive : Theme.Colors.onGlassFill
    }
}
