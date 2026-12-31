import SwiftUI
import XVP

/// Shows the film from its start to its end. A viewer drags on it, and sees what is there
/// before going there.
struct TimelineBar: View {
  static let height: CGFloat = 18

  let session: Session
  @State private var width: CGFloat = 0
  /// Where the pointer is.
  @State private var pointer: CGFloat?
  /// Where the film is below the pointer, if it rests at a place of its own.
  @State private var rested: TimeInterval?
  @State private var detents: Detents?
  @State private var movement = TimelineDrag()
  @State private var movingLoop = false

  var body: some View {
    let isActive = pointer != nil || session.scrubbing.isActive
    let share = pointer.map(share(at:))
    TimelineTrack(session: session, width: width, isActive: isActive, pointer: share)
      .frame(height: Self.height)
      .contentShape(.rect)
      .onGeometryChange(for: CGFloat.self) {
        $0.size.width
      } action: {
        width = $0
      }
      .onContinuousHover { phase in
        guard detents == nil, !movingLoop else { return }
        if case .active(let point) = phase { look(at: point.x) } else { lookAway() }
      }
      .gesture(
        DragGesture(minimumDistance: 0)
          .onChanged { value in
            let point = movement.move(to: value.location, width: width)
            drag(to: point, at: value.time.timeIntervalSinceReferenceDate)
          }
          .onEnded { _ in
            movement = TimelineDrag()
            detents = nil
            lookAway()
            session.scrubbing.end()
            session.dismissResume()
          }
      )
      .overlay(alignment: .bottomLeading) {
        if let pointer, session.canSeek, !session.isMiniPlayer {
          TimelinePreview(
            session: session, time: rested ?? time(at: pointer), x: pointer, width: width,
            precise: movingLoop || session.scrubbing.isActive)
        }
      }
      .accessibilityRepresentation { SpokenTimeline(session: session) }
      .overlay {
        if let loop = session.player.repeatedSection,
          let range = session.player.timeline?.seekableRange, range.upperBound > range.lowerBound
        {
          ForEach(LoopEnd.allCases, id: \.self) { end in
            LoopHandle(end: end, loop: loop, range: range, width: width, notices: session.notices) {
              next in
              movingLoop = next != nil
              if let next {
                session.player.repeatedSection = next
                let time = end.time(in: next)
                look(
                  at: width * (time - range.lowerBound) / (range.upperBound - range.lowerBound),
                  rested: time)
              } else {
                lookAway()
              }
            }
          }
        }
      }
      .onDisappear {
        movement = TimelineDrag()
        detents = nil
        movingLoop = false
        lookAway()
      }
      .disabled(!session.canSeek)
  }

  private func share(at x: CGFloat) -> Double {
    width > 0 ? min(max(x / width, 0), 1) : 0
  }

  private func time(at x: CGFloat) -> TimeInterval {
    guard let range = session.player.timeline?.seekableRange else { return 0 }
    return range.lowerBound + (range.upperBound - range.lowerBound) * share(at: x)
  }

  /// Slowly, it rests at chapters and at other places that matter.
  private func drag(to x: CGFloat, at moment: TimeInterval) {
    guard let range = session.player.timeline?.seekableRange, width > 0 else { return }
    let length = max(range.upperBound - range.lowerBound, 0.001)
    let scale = width / length
    // The drag begins before it asks for the places, because one of them is where it began.
    session.scrubbing.begin()
    var detents = detents ?? Detents(scale: scale)
    let free = time(at: x)
    let rest = detents.move(
      to: free, at: moment, stops: session.stops(apart: 24 / scale), isFree: NSEvent.isFree)
    self.detents = detents
    session.scrubbing.move(to: rest.value)
    let isResting = rest.value != free
    look(at: isResting ? (rest.value - range.lowerBound) * scale : x, rested: rest.value)
    if rest.arrives { Haptics.align(session.preferences) }
  }

  private func look(at x: CGFloat, rested: TimeInterval? = nil) {
    pointer = min(max(x, 0), width)
    self.rested = rested
    let preview = rested ?? time(at: x)
    if session.player.pictureSize != nil {
      session.player.previewTime = session.permitsPreview(at: preview) ? preview : nil
    }
  }

  private func lookAway() {
    pointer = nil
    rested = nil
    session.player.previewTime = nil
  }
}

/// The line itself: chapters with a gap between them, what is loaded, what was seen and the
/// loop.
private struct TimelineTrack: View {
  let session: Session
  let width: CGFloat
  let isActive: Bool
  /// Where the pointer is, from 0 to 1.
  let pointer: Double?
  @State private var moment: TimeInterval?
  @Environment(\.displayScale) private var displayScale

  var body: some View {
    let player = session.player
    let range = player.timeline?.seekableRange ?? 0...1
    let time = session.scrubbing.time ?? moment ?? player.clock.time
    // What one pixel of the screen stands for. Nothing is known before the first layout.
    let pixel = width > 0 ? (range.upperBound - range.lowerBound) / (width * displayScale) : 0
    let chapters = session.chapters.map(\.start)
    let buffered = player.bufferedRanges
    let bookmarks = session.markers.map(\.time)
    let loop = player.repeatedSection
    let loopStart = session.loopStart
    let origin = session.scrubbing.origin
    Canvas { context, size in
      let length = max(range.upperBound - range.lowerBound, 0.001)
      func x(_ time: TimeInterval) -> CGFloat {
        CGFloat(min(max((time - range.lowerBound) / length, 0), 1)) * size.width
      }
      let height: CGFloat = isActive ? 6 : 4
      let top = (size.height - height) / 2
      func bar(_ from: CGFloat, _ to: CGFloat) -> CGRect {
        CGRect(x: from, y: top, width: max(to - from, 0), height: height)
      }
      var track = Path()
      let marks = [0] + chapters.map(x).filter { $0 > 3 && $0 < size.width - 3 } + [size.width]
      for (from, to) in zip(marks, marks.dropFirst()) {
        let gap: CGFloat = to < size.width ? 2 : 0
        track.addRoundedRect(
          in: bar(from, to - gap), cornerSize: CGSize(width: height / 2, height: height / 2))
      }
      var line = context
      line.clip(to: track)
      line.fill(Path(bar(0, size.width)), with: .style(.quaternary))
      for part in buffered {
        line.fill(Path(bar(x(part.lowerBound), x(part.upperBound))), with: .style(.tertiary))
      }
      if let pointer {
        line.fill(Path(bar(0, pointer * size.width)), with: .style(.quaternary))
      }
      line.fill(Path(bar(0, x(time))), with: .style(.primary))
      for mark in bookmarks {
        context.fill(
          Path(ellipseIn: CGRect(x: x(mark) - 2.5, y: 1, width: 5, height: 5)), with: .style(.tint))
      }
      let loopMarks = loop.map { [$0.lowerBound, $0.upperBound] } ?? loopStart.map { [$0] } ?? []
      if let loop {
        // Below the line, because the tint cannot be told from the part that was seen.
        let from = x(loop.lowerBound)
        context.fill(
          Path(CGRect(x: from, y: size.height - 3, width: x(loop.upperBound) - from, height: 2)),
          with: .style(.tint))
      }
      for mark in loopMarks {
        context.fill(
          Path(
            roundedRect: CGRect(x: x(mark) - 1.5, y: 2, width: 3, height: size.height - 3),
            cornerRadius: 1.5), with: .style(.tint))
      }
      if let origin {
        // The way back, for somebody who only wanted to look.
        context.fill(
          Path(
            roundedRect: CGRect(x: x(origin) - 1, y: 2, width: 2, height: size.height - 4),
            cornerRadius: 1), with: .style(.secondary))
      }
      let radius: CGFloat = isActive ? 7 : 5
      let knob = CGRect(
        x: min(max(x(time), radius), size.width - radius) - radius, y: size.height / 2 - radius,
        width: 2 * radius, height: 2 * radius)
      var above = context
      above.addFilter(.shadow(color: .black.opacity(0.35), radius: 1.5, y: 0.5))
      above.fill(Path(ellipseIn: knob), with: .color(.white))
    }
    .opacity(session.canSeek ? 1 : 0.4)
    .background {
      ClockWatch(clock: player.clock, step: pixel, time: $moment)
    }
  }
}

/// Follows the clock in steps that somebody can see. The clock itself changes ten times a
/// second, and what reads it is drawn as often.
struct ClockWatch: View {
  let clock: PlaybackClock
  let step: TimeInterval
  /// Nil until the first look at the clock.
  @Binding var time: TimeInterval?

  var body: some View {
    let shown = step > 0 ? (clock.time / step).rounded(.down) * step : clock.time
    Color.clear.onChange(of: shown, initial: true) { time = shown }
  }
}

/// A small picture by the pointer, with the time and the chapter.
struct TimelinePreview: View {
  let session: Session
  let time: TimeInterval
  let x: CGFloat
  let width: CGFloat
  let precise: Bool

  private static let size = CGSize(width: 184, height: 104)
  /// Between the preview and the controls. It covers none of their buttons.
  private static let gap: CGFloat = 6

  @Environment(\.playerHeight) private var height
  @Environment(\.titleBarHeight) private var titleBar

  var body: some View {
    let player = session.player
    let controls = session.controlsFrame ?? .zero
    let room = Self.room(around: controls, height: height, titleBar: titleBar)
    let half = Self.size.width / 2 + 6
    let allowed = session.permitsPreview(at: time)
    let chapter = allowed ? player.info.chapter(at: time) : nil
    let imageHeight = min(Self.size.height, room.height - (chapter == nil ? 36 : 52))
    let label = Text(
      precise
        ? Timecode.precise(time, in: player.duration) : Timecode.text(time, in: player.duration)
    ).fontWeight(.semibold).monospacedDigit()
    ViewThatFits(in: .vertical) {
      VStack(spacing: 5) {
        if allowed, imageHeight >= 32, let image = player.previewImage {
          picture(image, height: imageHeight)
        }
        VStack(spacing: 1) {
          if let chapter {
            Text(Session.name(of: chapter, in: session.chapters)).lineLimit(1)
              .foregroundStyle(.secondary)
          }
          label
        }
      }
      label
    }
    .font(.subheadline)
    .padding(6)
    .frame(maxWidth: Self.size.width + 12)
    .onPane(cornerRadius: 12)
    .fixedSize(horizontal: true, vertical: false)
    .frame(height: room.height, alignment: room.below ? .top : .bottom)
    .frame(width: 0, height: 0, alignment: room.below ? .top : .bottom)
    .offset(x: width > 2 * half ? min(max(x, half), width - half) : width / 2)
    .offset(y: ControllerView.bottom + (room.below ? Self.gap : -controls.height - Self.gap))
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }

  /// A turned picture lies on its side in the layout, which does not know about the turn.
  private func picture(_ image: CGImage, height: CGFloat) -> some View {
    let isTurned = !session.picture.turns.isMultiple(of: 2)
    let limit =
      isTurned
      ? CGSize(width: height, height: Self.size.width)
      : CGSize(width: Self.size.width, height: height)
    let size = WindowGeometry.fit(CGSize(width: image.width, height: image.height), in: limit)
    return Image(decorative: image, scale: 1).resizable()
      .frame(width: size.width, height: size.height)
      .rotationEffect(.degrees(Double(session.picture.turns) * 90))
      .scaleEffect(x: session.picture.isMirrored ? -1 : 1)
      .frame(
        width: isTurned ? size.height : size.width, height: isTurned ? size.width : size.height
      )
      .clipShape(ContainerRelativeShape())
  }

  static func room(around controls: CGRect, height: CGFloat, titleBar: CGFloat) -> (
    below: Bool, height: CGFloat
  ) {
    let above = max(0, controls.minY - titleBar - gap)
    let below = max(0, height - controls.maxY - gap)
    if above >= Self.size.height + 52 || above >= below { return (false, above) }
    return (true, below)
  }
}

/// What VoiceOver finds in place of the line.
private struct SpokenTimeline: View {
  let session: Session

  var body: some View {
    let player = session.player
    let range = player.timeline?.seekableRange ?? 0...1
    let length = range.upperBound - range.lowerBound
    // SwiftUI ends the application if a step is longer than the whole range.
    let hasRoom = length > 0.2
    Slider(
      value: Binding {
        min(max(player.clock.time, range.lowerBound), range.upperBound)
      } set: {
        session.seek(to: $0, quietly: true)
      },
      in: hasRoom ? range : 0...1, step: max(length / 100, 0.1)
    ) {
      Text(String(localized: .macTimeline))
    }
    .accessibilityValue(place)
  }

  /// The timeline of a live stream moves all the time, so there it is how far behind it is.
  private var place: String {
    let player = session.player
    let time = player.clock.time
    guard player.isLive, let timeline = player.timeline else {
      return String(
        localized: .macSpokenPosition(Timecode.spoken(time), Timecode.spoken(player.duration ?? 0)))
    }
    if timeline.isAtEdge(time) { return String(localized: .macLive) }
    return String(
      localized: .macBehindLive(Timecode.spoken(timeline.seekableRange.upperBound - time)))
  }
}

struct LoopHandle: View {
  let end: LoopEnd
  let loop: ClosedRange<Double>
  let range: ClosedRange<Double>
  let width: CGFloat
  let notices: Notices
  let change: (ClosedRange<Double>?) -> Void
  @State private var origin: Double?
  @State private var hovered = false

  var body: some View {
    let time = end.time(in: loop)
    let length = range.upperBound - range.lowerBound
    let x = width * (time - range.lowerBound) / length
    let label = String(localized: end == .start ? .macSetLoopStart : .macSetLoopEnd)
    Capsule()
      .fill(.tint)
      .frame(width: hovered || origin != nil ? 6 : 4, height: 16)
      .frame(width: 14, height: 20, alignment: end == .start ? .trailing : .leading)
      .contentShape(.rect)
      .onHover { hovered = $0 }
      .gesture(
        DragGesture(minimumDistance: 1, coordinateSpace: .global)
          .onChanged { value in
            guard width > 0 else { return }
            if origin == nil { origin = time }
            let target = (origin ?? time) + value.translation.width * length / width
            change(end.moving(loop, to: target, in: range))
          }
          .onEnded { _ in
            origin = nil
            change(nil)
          }
      )
      .onDisappear { if origin != nil { change(nil) } }
      .focusable(interactions: .activate)
      .onMoveCommand { direction in
        if direction == .left || direction == .right { step(forward: direction == .right) }
      }
      .help(label)
      .accessibilityRepresentation {
        Slider(
          value: Binding(get: { time }, set: adjust),
          in: range, step: min(0.1, length)
        ) { Text(label) }
        .accessibilityValue(Timecode.spoken(time, tenths: true))
      }
      .position(x: x + (end == .start ? -5 : 5), y: TimelineBar.height / 2)
  }

  private func step(forward: Bool) {
    adjust(end.time(in: loop) + (forward ? 0.1 : -0.1))
  }

  private func adjust(_ value: Double) {
    let next = end.moving(loop, to: value, in: range)
    guard next != loop else { return }
    change(next)
    change(nil)
    notices.show(
      "repeat",
      String(
        localized: .macLoopFromTo(
          Timecode.precise(next.lowerBound), Timecode.precise(next.upperBound))))
  }
}
