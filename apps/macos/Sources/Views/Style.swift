import AppKit
import SwiftUI

extension NSColor {
  /// Teal on a light background and mint on a dark one, as `brand/README.md` says. The system
  /// asks again when the appearance or its contrast changes.
  nonisolated static let brand = NSColor(name: nil) { appearance in
    let known: [NSAppearance.Name] = [
      .aqua, .darkAqua, .accessibilityHighContrastAqua, .accessibilityHighContrastDarkAqua,
    ]
    return switch appearance.bestMatch(from: known) {
    case .darkAqua: NSColor(srgbRed: 103 / 255, green: 249 / 255, blue: 209 / 255, alpha: 1)
    case .accessibilityHighContrastDarkAqua:
      NSColor(srgbRed: 158 / 255, green: 1, blue: 228 / 255, alpha: 1)
    case .accessibilityHighContrastAqua:
      NSColor(srgbRed: 6 / 255, green: 90 / 255, blue: 72 / 255, alpha: 1)
    default: NSColor(srgbRed: 8 / 255, green: 118 / 255, blue: 94 / 255, alpha: 1)
    }
  }
}

extension ShapeStyle where Self == Color {
  /// The color of the brand.
  static var brand: Color { Color(nsColor: .brand) }
}

extension Animation {
  /// The controls, the notes and the title bar come and go together.
  static let chrome = Animation.easeInOut(duration: Chrome.fade)
  /// The side panel, and the controls that make room for it.
  static let panel = Animation.smooth(duration: 0.28)
}

/// Distances that several views share.
enum Layout {
  /// Between the edge of the window and what floats over the film.
  static let margin: CGFloat = 12
}

extension EnvironmentValues {
  /// How much of the top of the window its title bar covers. Nothing in full screen.
  @Entry var titleBarHeight: CGFloat = 0
}

/// Shows that the window takes what somebody drags over it.
struct DropFrame: View {
  private static let line: CGFloat = 3
  private static let gap: CGFloat = 4

  var body: some View {
    Group {
      if #available(macOS 26, *) {
        ConcentricRectangle(corners: .concentric(minimum: 6), isUniform: true)
          .stroke(.tint, lineWidth: Self.line)
      } else {
        RoundedRectangle(cornerRadius: 6).stroke(.tint, lineWidth: Self.line)
      }
    }
    .padding(Self.gap + Self.line / 2)
    .allowsHitTesting(false)
  }
}
