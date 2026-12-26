import SwiftUI

/// Times as a clock shows them.
enum Stamp {
  static func text(_ seconds: Double, locale: Locale = .current) -> String {
    guard seconds.isFinite, seconds < 1e9 else { return "–:––" }
    let duration = Duration.seconds(max(0, seconds).rounded(.down))
    return seconds >= 3600
      ? duration.formatted(.time(pattern: .hourMinuteSecond).locale(locale))
      : duration.formatted(.time(pattern: .minuteSecond).locale(locale))
  }
}

/// The small picture, the chapter and the time of a position.
struct PreviewLabel: View {
  let image: CGImage?
  var chapter = ""
  let text: String

  var body: some View {
    VStack(spacing: 4) {
      if let image {
        Image(decorative: image, scale: 1).resizable().scaledToFit()
          .frame(maxWidth: width, maxHeight: width)
          .clipShape(.rect(cornerRadius: 8))
          .shadow(radius: 6)
      }
      if !chapter.isEmpty {
        Text(verbatim: chapter).font(.caption.bold()).lineLimit(1)
          .frame(maxWidth: width * 1.5).shadow(radius: 3)
      }
      Text(verbatim: text).font(.caption.monospacedDigit().bold())
        .padding(.horizontal, 8).padding(.vertical, 3)
        .background(.black.opacity(0.75), in: .capsule)
    }
    .foregroundStyle(.white)
    .fixedSize()
  }

  /// Stay over a point of the line below, as far as its ends allow.
  func above(_ x: CGFloat, of width: CGFloat) -> some View {
    visualEffect { view, geometry in
      let half = geometry.size.width / 2
      return view.offset(x: min(max(x - half, 0), max(0, width - 2 * half)), y: -32)
    }
    .allowsHitTesting(false)
  }

  private var width: CGFloat {
    #if os(tvOS)
      320
    #else
      160
    #endif
  }
}

/// A line with what is loaded and where the player is. A gap marks where a chapter begins.
struct Rail: View {
  let range: ClosedRange<Double>
  let position: Double
  let loaded: [Range<Double>]
  var chapters: [Chapter] = []
  let isExpanded: Bool

  var body: some View {
    Canvas { context, size in
      let length = range.upperBound - range.lowerBound
      guard length > 0, length.isFinite, position.isFinite else { return }
      func x(_ time: Double) -> CGFloat {
        size.width * min(1, max(0, (time - range.lowerBound) / length))
      }
      let line = CGRect(origin: .zero, size: size)
      context.clip(to: Path(roundedRect: line, cornerRadius: size.height / 2))
      context.fill(Path(line), with: .style(.foreground.opacity(0.25)))
      for span in loaded where span.upperBound > range.lowerBound {
        let start = x(span.lowerBound)
        let bar = CGRect(x: start, y: 0, width: x(span.upperBound) - start, height: size.height)
        context.fill(Path(bar), with: .style(.foreground.opacity(0.35)))
      }
      let played = CGRect(x: 0, y: 0, width: x(position), height: size.height)
      context.fill(Path(played), with: .style(.foreground))
      context.blendMode = .clear
      for start in Self.gaps(chapters, in: range, width: size.width) {
        let gap = CGRect(x: start - 1, y: 0, width: 2, height: size.height)
        context.fill(Path(gap), with: .color(.black))
      }
    }
    .frame(height: height)
    .animation(.snappy(duration: 0.2), value: isExpanded)
  }

  /// Where chapters begin. There are none if they are so short that the line would fall to
  /// pieces.
  static func gaps(_ chapters: [Chapter], in range: ClosedRange<Double>, width: CGFloat)
    -> [CGFloat]
  {
    let length = range.upperBound - range.lowerBound
    guard length > 0, length.isFinite, CGFloat(chapters.count) * 4 <= width else { return [] }
    let inside = chapters.map(\.start).filter { range.lowerBound < $0 && $0 < range.upperBound }
    let gaps = Set(inside).sorted().map { width * CGFloat(($0 - range.lowerBound) / length) }
    var last: CGFloat = 0
    for gap in gaps + [width] {
      guard gap - last >= 4 else { return [] }
      last = gap
    }
    return gaps
  }

  private var height: CGFloat {
    #if os(tvOS)
      isExpanded ? 14 : 8
    #else
      isExpanded ? 12 : 6
    #endif
  }
}

/// Where the player is, what is loaded, and the way to anywhere else. It is part of
/// ``PlayerControls``, and here for controls of your own.
///
/// On a touch screen and on a Mac, it is a line to drag. On an Apple TV it takes the focus,
/// and a press to the left or right goes back or forward. While the player is paused, presses
/// and a finger on the remote look for a place first. Select plays from there, and Back goes
/// back.
public struct PlayerTimeline: View {
  private let player: Player
  #if os(tvOS)
    @FocusState private var hasFocus: Bool
  #endif

  public init(_ player: Player) { self.player = player }

  /// The line, or a button in the shape of one on an Apple TV.
  public var body: some View {
    #if os(tvOS)
      TransportButton(player: player, item: nil, hasFocus: hasFocus)
        .focused($hasFocus)
    #else
      Group {
        if let timeline = player.timeline {
          ScrubberTrack(player: player, range: timeline.seekableRange, isLive: timeline.isLive)
        } else {
          Rail(range: 0...1, position: 0, loaded: [], isExpanded: false).frame(height: 28)
        }
      }
      // Time runs from left to right in every language.
      .environment(\.layoutDirection, .leftToRight)
    #endif
  }
}

#if !os(tvOS)
  private struct ScrubberTrack: View {
    let player: Player
    let range: ClosedRange<Double>
    let isLive: Bool
    @Environment(ControlsPresence.self) private var presence: ControlsPresence?
    @Environment(\.locale) private var locale
    /// Points from the leading edge. Seconds would move along with a live stream.
    @GestureState private var finger: CGFloat?
    @State private var pointer: CGFloat?
    @State private var width: CGFloat = 1

    var body: some View {
      let position = finger.map(time) ?? player.clock.time
      Rail(
        range: range, position: position, loaded: player.bufferedRanges,
        chapters: player.info.chapters, isExpanded: finger != nil || pointer != nil
      )
      .frame(height: 28)
      .onGeometryChange(for: CGFloat.self) {
        $0.size.width
      } action: {
        width = max($0, 1)
      }
      .overlay(alignment: .bottomLeading) {
        if let x = finger ?? pointer {
          PreviewLabel(
            image: player.previewImage, chapter: player.info.chapter(at: time(x))?.title ?? "",
            text: text(time(x))
          )
          .above(x, of: width)
        }
      }
      .contentShape(.rect)
      #if os(macOS)
        .onContinuousHover { phase in
          switch phase {
          case .active(let point): pointer = point.x
          case .ended: pointer = nil
          }
        }
      #endif
      .gesture(
        DragGesture(minimumDistance: 0)
          .updating($finger) { value, finger, _ in finger = value.location.x }
          .onEnded { player.seek(to: time($0.location.x)) }
      )
      .onChange(of: finger ?? pointer) { _, x in player.previewTime = x.map(time) }
      .onChange(of: finger != nil) { _, isDragged in presence?.isScrubbing = isDragged }
      .onDisappear {
        player.previewTime = nil
        presence?.isScrubbing = false
      }
      .accessibilityRepresentation {
        let length = range.upperBound - range.lowerBound
        if length > 0 {
          // A slider ends the application if one step is longer than all of it.
          Slider(
            value: Binding(get: { player.clock.time }, set: { player.seek(to: $0) }), in: range,
            step: min(10, length / 10)
          ) {
            Text(verbatim: ControlLabels(locale).seek)
          }
          .accessibilityValue(Text(verbatim: spoken))
        }
      }
    }

    private func time(_ x: CGFloat) -> Double {
      let share = min(max(x / width, 0), 1)
      return range.lowerBound + (range.upperBound - range.lowerBound) * share
    }

    private func text(_ time: Double) -> String {
      isLive
        ? "−" + Stamp.text(range.upperBound - time, locale: locale)
        : Stamp.text(time - range.lowerBound, locale: locale)
    }

    private var spoken: String {
      ControlLabels(locale).position(
        Stamp.text(player.clock.time - range.lowerBound, locale: locale),
        Stamp.text(range.upperBound - range.lowerBound, locale: locale))
    }
  }
#endif
