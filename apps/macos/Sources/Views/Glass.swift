import SwiftUI

extension View {
  func onPane(cornerRadius: CGFloat) -> some View {
    let shape = RoundedRectangle(cornerRadius: cornerRadius)
    return containerShape(shape).modifier(MaterialPane(shape: shape))
  }
}

private struct MaterialPane<Pane: InsettableShape>: ViewModifier {
  let shape: Pane
  @Environment(\.displayScale) private var displayScale
  @Environment(\.accessibilityReduceTransparency) private var solid
  @Environment(\.colorSchemeContrast) private var contrast

  func body(content: Content) -> some View {
    if solid || contrast == .increased {
      content.background(Color(nsColor: .windowBackgroundColor), in: shape)
        .overlay { shape.strokeBorder(.secondary).allowsHitTesting(false) }
    } else {
      // Keep secondary labels legible even when the frame behind the material is white.
      content.background(.black.opacity(0.30), in: shape)
        .background(.ultraThickMaterial, in: shape)
        .overlay {
          shape.strokeBorder(.separator, lineWidth: 1 / displayScale).allowsHitTesting(false)
        }
    }
  }
}

/// A round player button, with a symbol that fits its size.
enum ButtonSize: CGFloat {
  case small = 24
  case regular = 28
  case large = 32
  case extraLarge = 42

  var symbol: Font {
    switch self {
    case .small: .system(size: 12, weight: .semibold)
    case .regular: .system(size: 14)
    case .large: .system(size: 18)
    case .extraLarge: .system(size: 16, weight: .semibold)
    }
  }
}

struct ControlButtonStyle: ButtonStyle {
  var size = ButtonSize.regular
  var isOn = false

  func makeBody(configuration: Configuration) -> some View {
    ControlFace(size: size, isOn: isOn, isPressed: configuration.isPressed) {
      configuration.label
    }
  }
}

/// The symbol, and a circle behind it below the pointer or while it is on.
struct ControlFace<Label: View>: View {
  var size = ButtonSize.regular
  var isOn = false
  var isPressed = false
  @ViewBuilder let label: Label
  @Environment(\.isEnabled) private var isEnabled
  @State private var isHovered = false
  @Environment(\.accessibilityReduceMotion) private var still
  @Environment(\.accessibilityDifferentiateWithoutColor) private var distinguish
  @Environment(\.colorSchemeContrast) private var contrast

  var body: some View {
    let isLit = isOn || isHovered && isEnabled
    label
      .labelStyle(.iconOnly)
      .font(size.symbol)
      .foregroundStyle(isOn ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
      .opacity(isEnabled ? (isPressed ? 0.6 : 1) : 0.35)
      .frame(width: size.rawValue, height: size.rawValue)
      .background(isLit ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .circle)
      .overlay {
        if isOn && (distinguish || contrast == .increased) {
          Circle().strokeBorder(.primary, lineWidth: 1.5).allowsHitTesting(false)
        }
      }
      .contentShape(.circle)
      .onHover { isHovered = $0 }
      .animation(still ? nil : .easeOut(duration: 0.12), value: isHovered)
      .accessibilityAddTraits(isOn ? .isSelected : [])
  }
}
