import AppKit
import SwiftUI
import VisionKit

/// Lies over the picture and below the controls, and takes clicks, drags and gestures.
struct Stage: View {
  let session: Session
  @State private var size = CGSize.zero
  /// The words in the picture, once the system found them.
  @State private var words: ImageAnalysis?

  var body: some View {
    let still = session.still
    StageArea(
      session: session, words: still == nil ? nil : words,
      place: session.picture.place(of: session.player.pictureSize ?? .zero, in: size),
      bottom: bottom, showsChrome: session.chrome.isVisible
    )
    .onGeometryChange(for: CGSize.self, of: \.size) { size = $0 }
    .task(id: still) {
      words = nil
      guard still != nil, ImageAnalyzer.isSupported else { return }
      // Nobody reads in a film that stops for a moment, and it costs energy.
      try? await Task.sleep(for: .milliseconds(400))
      guard !Task.isCancelled, let image = await session.player.snapshot() else { return }
      let kinds = ImageAnalyzer.Configuration([.text, .machineReadableCode])
      let found = try? await LiveText.analyzer.analyze(
        image, orientation: .up, configuration: kinds)
      if !Task.isCancelled { words = found }
    }
  }

  /// The room that controls at the bottom take.
  private var bottom: CGFloat {
    guard let controls = session.controlsFrame, controls.midY > size.height / 2 else {
      return Layout.margin
    }
    return size.height - controls.minY + Layout.margin
  }
}

private struct StageArea: NSViewRepresentable {
  let session: Session
  let words: ImageAnalysis?
  let place: CGRect
  let bottom: CGFloat
  let showsChrome: Bool

  func makeNSView(context: Context) -> StageView { StageView(session: session) }

  func updateNSView(_ view: StageView, context: Context) {
    view.words.show(words, at: place, above: bottom, hasButton: showsChrome)
  }
}

final class StageView: NSView {
  let words = LiveText()
  private let session: Session
  private var press: (point: CGPoint, wasFront: Bool)?
  private var isMoving = false
  private var axis = ScrollAxis()
  private var limit = Limit()
  /// Fingers that were on the trackpad before the pointer came here belong to something else.
  private var isScrolling = false

  init(session: Session) {
    self.session = session
    super.init(frame: .zero)
    setAccessibilityElement(false)
    words.autoresizingMask = [.width, .height]
    words.onSelect = { [weak session] in session?.selectedWords = $0 }
    addSubview(words)
  }

  required init?(coder: NSCoder) { nil }

  private var player: PlayerWindow? { window as? PlayerWindow }

  // MARK: The pointer

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    for area in trackingAreas { removeTrackingArea(area) }
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect],
        owner: self))
  }

  override func mouseEntered(with event: NSEvent) { noticePointer(event) }
  override func mouseMoved(with event: NSEvent) { noticePointer(event) }

  override func mouseExited(with event: NSEvent) {
    // The title bar lies over this view, and its buttons need their time.
    if let window, window.frame.contains(NSEvent.mouseLocation) { return }
    session.chrome.hold(.titleBar, false)
    session.chrome.hide()
  }

  private func noticePointer(_ event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    let bar = session.isFullScreen ? 0 : player?.titleBarHeight ?? 0
    session.chrome.show()
    session.chrome.hold(.titleBar, bar > 0 && point.y > bounds.maxY - bar)
  }

  // MARK: Clicks and drags

  override var mouseDownCanMoveWindow: Bool { false }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

  override func mouseDown(with event: NSEvent) {
    press = (event.locationInWindow, window?.isKeyWindow == true)
    window?.makeFirstResponder(nil)
  }

  override func mouseDragged(with event: NSEvent) {
    if isMoving { return dragPicture(event) }
    guard let press else { return }
    let way = hypot(
      event.locationInWindow.x - press.point.x, event.locationInWindow.y - press.point.y)
    guard way > 3 else { return }
    if session.isFullScreen { return dragPicture(event) }
    self.press = nil
    window?.performDrag(with: event)
  }

  /// A full screen has no window to move, so the hand takes a larger picture.
  private func dragPicture(_ event: NSEvent) {
    guard session.picture.zoom > 1 else { return }
    isMoving = true
    NSCursor.closedHand.set()
    session.movePicture(by: CGSize(width: event.deltaX, height: event.deltaY))
  }

  override func mouseUp(with event: NSEvent) {
    if isMoving {
      isMoving = false
      press = nil
      return NSCursor.arrow.set()
    }
    guard let press else { return }
    self.press = nil
    // The first click on a window behind another one only brings it to the front.
    guard press.wasFront else { return }
    switch event.clickCount {
    case 1: click()
    case 2:
      // The first of the two was no click of its own.
      if session.preferences.click == .playback { click() }
      session.window?.toggleFullScreen()
    default: break
    }
  }

  private func click() {
    switch session.preferences.click {
    case .controls: session.chrome.toggle()
    case .playback: session.togglePlayback()
    case .nothing: session.chrome.show()
    }
  }

  override func menu(for event: NSEvent) -> NSMenu? {
    NSHostingMenu(rootView: ContextMenu(session: session))
  }

  // MARK: The trackpad

  override func magnify(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    // AppKit counts from the bottom.
    session.window?.pinch(
      event,
      at: UnitPoint(
        x: point.x / max(bounds.width, 1), y: 1 - point.y / max(bounds.height, 1)))
  }

  /// A double tap with two fingers.
  override func smartMagnify(with event: NSEvent) { session.window?.toggleSize() }

  override func scrollWheel(with event: NSEvent) {
    if event.phase == .began || event.phase == .mayBegin {
      axis = ScrollAxis()
      limit = Limit()
      isScrolling = true
      (window as? PlayerWindow)?.scrolled = self
    }
    // A mouse has a wheel and no phases.
    if event.phase.isEmpty, event.momentumPhase.isEmpty { return turnWheel(event) }
    // What goes on after the fingers left would go too far.
    guard event.momentumPhase.isEmpty, isScrolling else { return }
    let sign: CGFloat = event.isDirectionInvertedFromDevice ? 1 : -1
    // What is larger than its window moves with the fingers, as everywhere on the Mac.
    if session.picture.zoom > 1 {
      session.movePicture(
        by: CGSize(width: event.scrollingDeltaX, height: event.scrollingDeltaY))
    } else if let way = axis.add(event.scrollingDeltaX * sign, event.scrollingDeltaY * sign),
      let direction = axis.direction
    {
      scroll(direction, way)
    }
    if event.phase == .ended || event.phase == .cancelled {
      isScrolling = false
      (window as? PlayerWindow)?.scrolled = nil
      session.scrubbing.end()
    }
  }

  private func scroll(_ direction: ScrollAxis.Direction, _ way: CGFloat) {
    guard way != 0 else { return }
    switch direction {
    case .vertical where session.preferences.scrollsVolume:
      // Fingers that go up make it louder.
      let old = Double(session.player.volume)
      session.changeVolume(by: Double(-way) * 0.004)
      arrive(at: Double(session.player.volume), from: old, in: 0...1, slack: 0.02)
    case .horizontal where session.preferences.scrollsTime && session.canSeek:
      let old = session.scrubbing.time ?? session.player.currentTime
      session.scrubbing.move(to: old + Double(way) * secondsPerPoint)
      guard let new = session.scrubbing.time, new != old else { return }
      session.showScrubbing()
      if let limits = session.scrubbing.limits {
        arrive(at: new, from: old, in: limits, slack: 10 * secondsPerPoint)
      }
    default: break
    }
  }

  /// The notice on the picture shows the same end.
  private func arrive(
    at new: Double, from old: Double, in range: ClosedRange<Double>, slack: Double
  ) {
    if limit.arrives(at: new, from: old, in: range, slack: slack) {
      Haptics.align(session.preferences)
    }
  }

  /// A short clip needs smaller steps than a film.
  private var secondsPerPoint: Double {
    min(max((session.player.duration ?? 600) / 2400, 0.02), 0.25)
  }

  private func turnWheel(_ event: NSEvent) {
    guard session.preferences.scrollsVolume, event.scrollingDeltaY != 0 else { return }
    let sign: Double = event.isDirectionInvertedFromDevice ? -1 : 1
    session.changeVolume(by: sign * (event.scrollingDeltaY > 0 ? 0.05 : -0.05))
  }
}
