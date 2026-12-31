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

extension View {
  /// Media time and the pointer use physical coordinates, even when the interface mirrors.
  func playbackCoordinates() -> some View {
    environment(\.layoutDirection, .leftToRight)
  }
}

extension EnvironmentValues {
  /// How much of the top of the window its title bar covers. Nothing in full screen.
  @Entry var titleBarHeight: CGFloat = 0
  @Entry var playerHeight: CGFloat = 0
}

struct PrivateWindowLabel: View {
  var title: LocalizedStringResource = .macPrivateWindow

  var body: some View {
    Label(String(localized: title), systemImage: "hand.raised.fill")
      .accessibilityLabel(String(localized: .macPrivateWindow))
      .help(Text(.macPrivateWindowHelp))
  }
}

/// Keep the action reachable when a short window leaves little space above the controls.
struct PanePlaceholder<Actions: View>: View {
  let title: LocalizedStringResource
  let symbol: String
  let detail: LocalizedStringResource
  @ViewBuilder var actions: () -> Actions

  var body: some View {
    ViewThatFits(in: .vertical) {
      VStack(spacing: 12) {
        Image(systemName: symbol).font(.system(size: 32, weight: .regular))
          .foregroundStyle(.secondary).accessibilityHidden(true)
        message
        actions()
      }
      .padding(.vertical, 16)
      VStack(spacing: 8) {
        message
        actions()
      }
      VStack(spacing: 6) {
        Text(title).font(.headline)
        actions()
      }
    }
    .multilineTextAlignment(.center)
    .padding(.horizontal, 24)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private var message: some View {
    VStack(spacing: 4) {
      Text(title).font(.headline)
      Text(detail).font(.callout).foregroundStyle(.secondary)
        .fixedSize(horizontal: false, vertical: true)
    }
    .accessibilityElement(children: .combine)
  }
}
