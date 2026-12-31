import AVFoundation
import MediaAccessibility
import SwiftUI

/// How subtitles look. The default follows the settings of the viewer.
public struct SubtitleStyle: Sendable, Equatable {
  /// What sets the letters apart from the picture.
  public enum Edge: Sendable, Hashable, CaseIterable {
    /// Nothing.
    case none
    /// A soft shadow to the lower right.
    case shadow
    /// A black line around the letters.
    case outline
    /// A hard black edge to the lower right.
    case raised
    /// A hard black edge to the upper left.
    case depressed
  }

  /// The font of the letters, with their size.
  public var font: Font
  /// The color of the letters.
  public var foreground: Color
  /// The color right behind the letters.
  public var background: Color
  /// The color of the box around the text, below ``background``.
  public var window: Color
  /// What sets the letters apart from the picture.
  public var edge: Edge
  /// How wide ``edge`` is, in points. Nil for what suits text of the usual size.
  public var edgeWidth: CGFloat?

  public init(
    font: Font = .headline, foreground: Color = .white, background: Color = .black.opacity(0.78),
    window: Color = .clear, edge: Edge = .none, edgeWidth: CGFloat? = nil
  ) {
    self.font = font
    self.foreground = foreground
    self.background = background
    self.window = window
    self.edge = edge
    self.edgeWidth = edgeWidth
  }

  /// What the viewer chose for subtitles in the settings of the device.
  @MainActor public static var system: SubtitleStyle { system(size: baseSize) }

  /// What the viewer chose for subtitles in the settings of the device, for letters of this
  /// size. The size that they chose there comes on top.
  @MainActor public static func system(size: CGFloat) -> SubtitleStyle {
    let domain = MACaptionAppearanceDomain.user
    let edgeWidth = size > baseSize ? CaptionAppearance.edgeWidth * size / baseSize : nil
    let size = size * MACaptionAppearanceGetRelativeCharacterSize(domain, nil)
    let typeface = MACaptionAppearanceCopyFontDescriptorForStyle(domain, nil, .default)
      .takeRetainedValue()
    return SubtitleStyle(
      font: Font(CTFontCreateWithFontDescriptor(typeface, size, nil)),
      foreground: Color(
        cgColor: MACaptionAppearanceCopyForegroundColor(domain, nil).takeRetainedValue()
      ).opacity(MACaptionAppearanceGetForegroundOpacity(domain, nil)),
      background: Color(
        cgColor: MACaptionAppearanceCopyBackgroundColor(domain, nil).takeRetainedValue()
      ).opacity(MACaptionAppearanceGetBackgroundOpacity(domain, nil)),
      window: Color(
        cgColor: MACaptionAppearanceCopyWindowColor(domain, nil).takeRetainedValue()
      ).opacity(MACaptionAppearanceGetWindowOpacity(domain, nil)),
      edge: Edge(MACaptionAppearanceGetTextEdgeStyle(domain, nil)), edgeWidth: edgeWidth)
  }

  private static var baseSize: CGFloat {
    #if os(tvOS)
      42
    #else
      18
    #endif
  }
}

extension SubtitleStyle.Edge {
  fileprivate init(_ style: MACaptionAppearanceTextEdgeStyle) {
    self =
      switch style {
      case .none: .none
      case .raised: .raised
      case .depressed: .depressed
      case .uniform: .outline
      case .dropShadow, .undefined: .shadow
      @unknown default: .shadow
      }
  }
}

extension EnvironmentValues {
  @Entry var subtitleStyle: SubtitleStyle?
  @Entry var subtitleSize: CGFloat?
  @Entry var subtitleInset: CGFloat?
  @Entry var subtitleTopInset: CGFloat = 0
  @Entry var subtitleTrailingInset: CGFloat = 0
}

extension View {
  /// How each ``PlayerView`` in here draws subtitles. Nil follows the settings of the viewer.
  public func subtitleStyle(_ style: SubtitleStyle?) -> some View {
    environment(\.subtitleStyle, style)
  }

  /// How large the letters of subtitles are in each ``PlayerView`` in here that follows the
  /// settings of the viewer, in points. The size that they chose there comes on top. Nil for
  /// the usual size, which is the same in a small window and on a full screen.
  public func subtitleSize(_ size: CGFloat?) -> some View {
    environment(\.subtitleSize, size)
  }

  /// Keep subtitles this far above the bottom of each ``PlayerView`` in here, such as above
  /// controls that are not part of it. Subtitles with a place of their own in the picture
  /// stay there. Nil leaves it to the view.
  ///
  /// - Parameter trailing: How much of the view something else covers at its trailing edge,
  ///   such as a panel. Subtitles are centered in what is left.
  public func subtitleInset(_ inset: CGFloat?, trailing: CGFloat = 0) -> some View {
    environment(\.subtitleInset, inset).environment(\.subtitleTrailingInset, trailing)
  }

  /// Keep the second language below controls at the top of the player.
  public func subtitleTopInset(_ inset: CGFloat) -> some View {
    environment(\.subtitleTopInset, inset)
  }
}

/// The subtitles of now, at the bottom of the picture. They make room for the controls.
struct SubtitleLayer: View {
  let player: Player
  @Environment(ControlsPresence.self) private var presence
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.subtitleStyle) private var chosen
  @Environment(\.subtitleSize) private var size
  @Environment(\.subtitleInset) private var wantedInset
  @Environment(\.subtitleTopInset) private var wantedTop
  @Environment(\.subtitleTrailingInset) private var covered
  @Environment(\.videoScaling) private var scaling
  @Environment(\.videoAspectRatio) private var ratio
  @Environment(\.videoTransform) private var transform
  /// How often the viewer came back from the settings.
  @State private var visits = 0

  var body: some View {
    let cues = player.cues
    let second = player.secondaryCues
    let style = style(visits)
    let inPicture = player.pictureInPicture.isActive && player.hasWindowText
    GeometryReader { area in
      if !inPicture, !cues.isEmpty || !second.isEmpty {
        let picture = picture(in: area.size)
        // The panel can cover just the bars around the picture.
        let trailing = max(0, covered - (area.size.width - picture.maxX))
        let appearance = CaptionAppearance(
          font: style.font, foreground: style.foreground, background: style.background,
          window: style.window, edge: style.edge, edgeWidth: style.edgeWidth)
        let controls = presence.isVisible && presence.hasControls
        let bottom = inset(picture, area.size)
        let space = picture.height - bottom
        let top = max(wantedTop - picture.minY, min(16, max(0, space - 96)))
        let limit =
          !cues.isEmpty && !second.isEmpty
          ? max(1, (space - top - 4) / 2) : nil
        ZStack {
          if !second.isEmpty {
            CaptionOverlay(
              cues: second, style: appearance, showsControls: controls,
              secondary: true, inset: top, trailing: trailing, maximumHeight: limit)
          }
          if !cues.isEmpty {
            CaptionOverlay(
              cues: cues, style: appearance, showsControls: controls,
              inset: bottom, trailing: trailing, maximumHeight: limit)
          }
        }
        .frame(width: picture.width, height: picture.height)
        .position(x: picture.midX, y: picture.midY)
      }
    }
    .allowsHitTesting(false)
    .onChange(of: style, initial: true) { _, style in
      player.windowStyle.ink = style.foreground.captionColor
      player.windowStyle.background = style.background.captionColor
      let scale = chosen == nil ? MACaptionAppearanceGetRelativeCharacterSize(.user, nil) : 1
      player.windowStyle.size = (size ?? 30) * scale
      player.windowStyle.followsSystem = chosen == nil
      player.windowStyle.edge = style.edge
      player.updateWindowText()
    }
    // Some viewers read them on a Braille display.
    .onChange(of: cues + second, initial: true) { previous, cues in
      guard !previous.isEmpty || !cues.isEmpty else { return }
      MACaptionAppearanceDidDisplayCaptions(cues.map(\.text) as CFArray)
    }
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: presence.isVisible)
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: wantedInset)
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: wantedTop)
    .animation(reduceMotion ? nil : .smooth(duration: 0.28), value: covered)
    .onReceive(
      NotificationCenter.default.publisher(
        for: Notification.Name(kMACaptionAppearanceSettingsChangedNotification as String))
    ) { _ in visits += 1 }
  }

  private func style(_ visits: Int) -> SubtitleStyle {
    chosen ?? size.map { .system(size: $0) } ?? .system
  }

  /// Where the picture is. Streams place subtitles in it, and not in the bars around it.
  private func picture(in area: CGSize) -> CGRect {
    var frame = PictureFrame(scaling: scaling, ratio: ratio, transform: transform)
      .visible(player.pictureSize, in: CGRect(origin: .zero, size: area))
    guard !player.cues.contains(where: { $0.placement != nil || $0.frame != nil }),
      !player.secondaryCues.contains(where: { $0.frame != nil })
    else { return frame }
    // A panel may leave only a sliver of a portrait movie. Use its side bars too.
    if covered > 0, area.width - covered - frame.minX < min(frame.width, 200) {
      frame.origin.x = 0
      frame.size.width = area.width
    }
    // Leave room for both languages even when the controls cover most of a wide film.
    if wantedTop > 0, frame.maxY - max(wantedTop, frame.minY) - inset(frame, area) < 96 {
      frame.origin.y = 0
      frame.size.height = area.height
    }
    return frame
  }

  private func inset(_ picture: CGRect, _ area: CGSize) -> CGFloat {
    #if os(tvOS)
      let (least, bar) = (CGFloat(54), CGFloat(230))
    #else
      let (least, bar) = (CGFloat(16), CGFloat(76))
    #endif
    if let wantedInset, wantedTop > 0, picture.height - wantedInset - wantedTop < 96 {
      return min(max(2, wantedInset), max(2, picture.height - wantedTop - 48))
    }
    let top: CGFloat
    if let wantedInset {
      top = area.height - wantedInset
    } else if presence.isVisible, presence.hasControls {
      top = (presence.barTop ?? area.height - bar) - 8
    } else {
      return least
    }
    // In a very small view, something has to be covered.
    return min(max(least, picture.maxY - top), max(least, picture.height * 0.6))
  }
}

extension Color {
  fileprivate var captionColor: UInt32 {
    let color = resolve(in: EnvironmentValues())
    let parts = [color.opacity, color.red, color.green, color.blue]
    return parts.reduce(0) { ($0 << 8) | UInt32((min(1, max(0, $1)) * 255).rounded()) }
  }
}
