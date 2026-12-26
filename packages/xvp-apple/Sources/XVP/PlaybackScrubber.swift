import SwiftUI

private struct PreviewBubble: View {
  let player: XVPPlayer
  let time: Double
  let stamp: String
  @State private var displayed: (key: Key, image: CGImage)?

  private struct Key: Hashable {
    let revision: UUID
    let time: Double
  }

  var body: some View {
    let key = Key(revision: player.previewRevision, time: time)
    VStack(spacing: 2) {
      if let displayed, displayed.key == key {
        Image(decorative: displayed.image, scale: 1)
          .resizable().scaledToFit()
          #if os(tvOS)
            .frame(width: 240, height: 135)
          #else
            .frame(width: 112, height: 63)
          #endif
      }
      Text(stamp).font(.caption.monospacedDigit().bold()).foregroundStyle(.white)
    }
    .fixedSize()
    .padding(.horizontal, 8).padding(.vertical, 4)
    .frame(minWidth: 72, minHeight: 28)
    .background(.black.opacity(0.85), in: .rect(cornerRadius: 12))
    .task(id: key) {
      displayed = nil
      do {
        if player.previewTrack == nil { try await Task.sleep(for: .milliseconds(90)) }
        guard let image = try await player.scrubPreview(at: time), !Task.isCancelled else {
          return
        }
        displayed = (key, image)
      } catch {
        // A preview never blocks dragging or reports a playback failure.
      }
    }
  }
}

#if os(iOS) || os(macOS)

  /// A buffered timeline for custom controls on either output path.
  /// Supply the player's current seekable range, including its DVR origin.
  public struct XVPPlaybackScrubber: View {
    private let player: XVPPlayer
    private let range: ClosedRange<Double>
    private let onError: ((any Error) -> Void)?

    public init(
      player: XVPPlayer, range: ClosedRange<Double>,
      onError: ((any Error) -> Void)? = nil
    ) {
      self.player = player
      self.range = range
      self.onError = onError
    }

    /// The timeline. Empty if the range has no length.
    public var body: some View {
      PlaybackScrubber(player: player, range: range, onError: onError)
    }
  }

  /// A drag previews locally and issues just one seek on release.
  /// Gesture cancellation automatically returns to the real playhead.
  struct PlaybackScrubber: View {
    @Environment(\.locale) private var locale
    let player: XVPPlayer
    let range: ClosedRange<Double>
    var onError: ((any Error) -> Void)? = nil
    // Keep pointer coordinates stable as the live window advances.
    @GestureState private var preview: CGFloat?
    @State private var hover: CGFloat?

    private var position: Double {
      min(
        range.upperBound,
        max(range.lowerBound, player.requestedPosition ?? player.currentTime))
    }

    private func time(_ seconds: Double) -> String {
      guard seconds.isFinite, seconds >= 0, seconds < Double(Int64.max) else { return "–:––" }
      let duration = Duration.seconds(seconds.rounded(.down))
      if seconds >= 3600 { return duration.formatted(.time(pattern: .hourMinuteSecond)) }
      return duration.formatted(.time(pattern: .minuteSecond))
    }

    // The upper bound is exclusive for pictures. At the right edge keep a
    // short display interval for a paused preview, even if the last audio
    // packet extends a few milliseconds past the video.
    static func destination(_ time: Double, in range: ClosedRange<Double>, paused: Bool) -> Double {
      let end = range.upperBound
      let margin = paused ? min(0.05, (end - range.lowerBound) / 10) : 0
      return min(end - margin, max(range.lowerBound, time))
    }

    private func seek(_ time: Double, session: UUID?) {
      let destination = Self.destination(time, in: range, paused: !player.wantsPlayback)
      Task {
        guard let session, session == player.connection else { return }
        do {
          try await player.seek(to: destination)
        } catch is CancellationError {
          return
        } catch {
          if session == player.connection { onError?(error) }
        }
      }
    }

    var body: some View {
      let seconds = range.upperBound - range.lowerBound
      if seconds.isFinite, seconds > 0, seconds / 10 > 0 {
        track(seconds: seconds, session: player.connection)
          .id(player.connection)
      }
    }

    private func track(seconds: Double, session: UUID?) -> some View {
      let spans = player.bufferedRanges
      let now = position
      let labels = ControlLabels(locale)
      return GeometryReader { area in
        let width = max(1, area.size.width - 20)
        let fraction = { (time: Double) in
          min(1, max(0, (time - range.lowerBound) / seconds))
        }
        let target = { (x: CGFloat) in
          range.lowerBound + seconds * min(1, max(0, (x - 10) / width))
        }
        BufferedRail(
          range: range, position: preview.map(target) ?? now, spans: spans, expanded: preview != nil
        )
        .overlay(alignment: .bottomLeading) {
          if let pointer = preview ?? hover {
            let at = Self.destination(target(pointer), in: range, paused: !player.wantsPlayback)
            let anchor = 10 + width * fraction(at)
            let railWidth = area.size.width
            PreviewBubble(player: player, time: at, stamp: time(at - range.lowerBound))
              .fixedSize()
              .offset(y: -area.size.height - 4)
              .visualEffect { view, geometry in
                let size = geometry.size
                let left = min(0, (railWidth - size.width) / 2)
                return view.offset(
                  x: max(left, min(railWidth - size.width, anchor - size.width / 2)))
              }
              .allowsHitTesting(false).accessibilityHidden(true)
          }
        }
        .contentShape(.rect)
        #if os(macOS)
          .onContinuousHover { phase in
            switch phase {
            case .active(let point): hover = point.x
            case .ended: hover = nil
            }
          }
        #endif
        .gesture(
          DragGesture(minimumDistance: 0)
            .updating($preview) { value, state, _ in state = value.location.x }
            .onEnded { value in
              seek(target(value.location.x), session: session)
            }
        )
      }
      .frame(height: 44)
      .accessibilityRepresentation {
        Slider(
          value: Binding(get: { now }, set: { seek($0, session: session) }),
          in: range, step: min(10, seconds / 10)
        )
        .accessibilityLabel(Text(verbatim: labels.seek))
        #if os(iOS)
          .accessibilityValue(labels.position(time(now - range.lowerBound), time(seconds)))
        #else
          .accessibilityHint(labels.position(time(now - range.lowerBound), time(seconds)))
        #endif
      }
    }
  }
#endif

/// The same media-to-pixel transform on touch, desktop and television.
/// Use actual loaded intervals so a hole between downloads stays visible.
private struct BufferedRail: View {
  let range: ClosedRange<Double>
  let position: Double
  let spans: [Range<Double>]
  let expanded: Bool

  var body: some View {
    Canvas { context, size in
      let length = range.upperBound - range.lowerBound
      guard length.isFinite, length > 0, position.isFinite, size.width > 20 else { return }
      let width = size.width - 20
      func x(_ time: Double) -> CGFloat {
        10 + width * min(1, max(0, (time - range.lowerBound) / length))
      }
      #if os(iOS) || os(tvOS)
        // Height also distinguishes the downloaded intervals from gaps.
        let height: CGFloat = expanded ? 8 : 6
      #else
        let height: CGFloat = expanded ? 6 : 4
      #endif
      let y = size.height / 2
      let rail = CGRect(x: 10, y: y - height / 2, width: width, height: height)
      let path = Path(roundedRect: rail, cornerRadius: height / 2)
      #if os(tvOS)
        // A focused remote button can have a light background. Inherit
        // its foreground just like the adjacent time labels.
        let ink = GraphicsContext.Shading.style(.foreground)
      #else
        let ink = GraphicsContext.Shading.color(.white)
      #endif
      #if os(iOS) || os(tvOS)
        #if os(tvOS)
          context.opacity = 0.28
        #else
          context.opacity = 0.48
        #endif
        context.fill(Path(roundedRect: rail.insetBy(dx: 0, dy: 1.5), cornerRadius: 2), with: ink)
      #else
        context.opacity = 0.23
        context.fill(path, with: ink)
      #endif
      context.opacity = 1
      context.drawLayer { track in
        track.clip(to: path)
        #if os(tvOS)
          track.opacity = 0.65
        #else
          track.opacity = 0.52
        #endif
        for span in spans {
          let left = x(span.lowerBound)
          let right = x(span.upperBound)
          guard right > left else { continue }
          let bar = CGRect(x: left, y: rail.minY, width: right - left, height: height)
          track.fill(Path(bar), with: ink)
        }
        track.opacity = 1
        track.fill(
          Path(CGRect(x: 10, y: rail.minY, width: x(position) - 10, height: height)),
          with: ink)
      }
      let radius: CGFloat = expanded ? 10 : 7
      let thumb = Path(
        ellipseIn: CGRect(
          x: x(position) - radius, y: y - radius, width: 2 * radius, height: 2 * radius))
      #if os(iOS)
        context.stroke(thumb, with: .color(.black), lineWidth: 3)
      #endif
      context.fill(thumb, with: ink)
    }
  }
}

#if os(tvOS)
  /// Noninteractive picture and timestamp for a remote seek. Place this
  /// alongside the focused button, outside its clipped label. Without a local
  /// file or a supplied preview track only the timestamp is shown.
  public struct XVPSeekPreview: View {
    private let player: XVPPlayer
    private let range: ClosedRange<Double>
    private let time: Double

    public init(player: XVPPlayer, range: ClosedRange<Double>, time: Double) {
      self.player = player
      self.range = range
      self.time = time
    }

    /// The timestamp, and a picture if there is one. Empty if the range has no length.
    public var body: some View {
      let seconds = range.upperBound - range.lowerBound
      if seconds.isFinite, seconds > 0, time.isFinite {
        let now = min(range.upperBound, max(range.lowerBound, time))
        let offset = player.isLive ? range.upperBound - now : now - range.lowerBound
        PreviewBubble(
          player: player, time: now,
          stamp: (player.isLive ? "−" : "") + XVPPlaybackTimeline.stamp(offset)
        )
        .allowsHitTesting(false)
        .accessibilityHidden(true)
      }
    }
  }

  /// A noninteractive timeline for a remote-controlled transport. Times are
  /// absolute media seconds, including the origin of a moving DVR window.
  public struct XVPPlaybackTimeline: View {
    @Environment(\.locale) private var locale
    private let player: XVPPlayer
    private let range: ClosedRange<Double>
    private let preview: Double?

    public init(player: XVPPlayer, range: ClosedRange<Double>, preview: Double? = nil) {
      self.player = player
      self.range = range
      self.preview = preview
    }

    /// The timeline with what is loaded. Empty if the range has no length.
    public var body: some View {
      let seconds = range.upperBound - range.lowerBound
      let time = preview ?? player.requestedPosition ?? player.currentTime
      if seconds.isFinite, seconds > 0, time.isFinite {
        let spans = player.bufferedRanges
        let now = min(range.upperBound, max(range.lowerBound, time))
        BufferedRail(range: range, position: now, spans: spans, expanded: preview != nil)
          .frame(height: 32)
          .accessibilityElement(children: .ignore)
          .accessibilityLabel(ControlLabels(locale).seek)
          .accessibilityValue(
            Self.accessibilityText(position: now, range: range, spans: spans, locale: locale))
      }
    }

    fileprivate static func stamp(_ value: Double, locale: Locale = .current) -> String {
      guard value.isFinite, value >= 0, value < Double(Int64.max) else { return "–:––" }
      let duration = Duration.seconds(value.rounded(.down))
      return value >= 3600
        ? duration.formatted(.time(pattern: .hourMinuteSecond).locale(locale))
        : duration.formatted(.time(pattern: .minuteSecond).locale(locale))
    }

    /// Describe the playhead relative to the window and the buffer available
    /// before the next gap. Use this value on a custom focusable parent.
    public static func accessibilityText(
      position: Double, range: ClosedRange<Double>, spans: [Range<Double>]
    )
      -> String
    {
      accessibilityText(position: position, range: range, spans: spans, locale: .current)
    }

    /// Use the same locale as the focusable timeline in a custom transport.
    public static func accessibilityText(
      position: Double, range: ClosedRange<Double>, spans: [Range<Double>], locale: Locale
    ) -> String {
      let labels = ControlLabels(locale)
      // A later disjoint range cannot prevent rebuffering at a gap.
      guard position.isFinite, (range.upperBound - range.lowerBound).isFinite else {
        return labels.unavailable
      }
      let position = min(range.upperBound, max(range.lowerBound, position))
      let end = spans.first { $0.contains(position) }?.upperBound ?? position
      let ahead = max(0, min(range.upperBound, end) - position)
      let progress = labels.position(
        stamp(position - range.lowerBound, locale: locale),
        stamp(range.upperBound - range.lowerBound, locale: locale))
      return progress + ", " + labels.buffered(ahead, locale: locale)
    }
  }
#endif
