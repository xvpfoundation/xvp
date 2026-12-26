import SwiftUI

extension View {
  /// Lay controls on a pane of Liquid Glass over the film.
  func onGlass(cornerRadius: CGFloat) -> some View {
    modifier(GlassPane(shape: .rect(cornerRadius: cornerRadius)))
  }

  /// Lay things to read on a pane that lets less of the film through than glass does.
  func onPane(cornerRadius: CGFloat) -> some View {
    modifier(MaterialPane(shape: .rect(cornerRadius: cornerRadius)))
  }
}

/// Panes of glass over the same film. Glass cannot show other glass, so the system draws them
/// together.
struct GlassGroup<Content: View>: View {
  @ViewBuilder let content: Content

  var body: some View {
    if #available(macOS 26, *) {
      GlassEffectContainer(spacing: 0) { content }
    } else {
      content
    }
  }
}

/// The system makes the glass opaque or gives it an edge, if the viewer asked for that.
private struct GlassPane<Pane: InsettableShape>: ViewModifier {
  let shape: Pane
  @Environment(\.appearsActive) private var isActive

  func body(content: Content) -> some View {
    if #available(macOS 26, *) {
      // White symbols have to be readable over snow, and glass alone gets too bright there. A
      // tint makes it darker in a window in front. In the others it makes it lighter, but there
      // the glass shows what lies right below it.
      content.glassEffect(isActive ? .regular.tint(.black.opacity(0.5)) : .regular, in: shape)
        .background(.black.opacity(isActive ? 0 : 0.7), in: shape)
    } else {
      content.modifier(MaterialPane(shape: shape))
    }
  }
}

private struct MaterialPane<Pane: InsettableShape>: ViewModifier {
  let shape: Pane

  func body(content: Content) -> some View {
    content
      .background(
        .ultraThickMaterial.shadow(.drop(color: .black.opacity(0.35), radius: 14, y: 4)), in: shape
      )
      .overlay { shape.strokeBorder(.separator).allowsHitTesting(false) }
  }
}

/// A round button on the glass, with a symbol that fits its size.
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
    case .extraLarge: .system(size: 27)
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

  var body: some View {
    let isLit = isOn || isHovered && isEnabled
    label
      .labelStyle(.iconOnly)
      .font(size.symbol)
      .foregroundStyle(isOn ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
      .opacity(isEnabled ? (isPressed ? 0.6 : 1) : 0.35)
      .frame(width: size.rawValue, height: size.rawValue)
      .background(isLit ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .circle)
      .contentShape(.circle)
      .onHover { isHovered = $0 }
      .animation(.easeOut(duration: 0.12), value: isHovered)
      .accessibilityAddTraits(isOn ? .isSelected : [])
  }
}
