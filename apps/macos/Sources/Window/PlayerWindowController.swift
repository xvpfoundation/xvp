import AppKit
import SwiftUI
import XVP

/// Gives a session its window, in the shape of its picture.
final class PlayerWindowController: NSObject, NSWindowDelegate {
  let session: Session
  let window: PlayerWindow
  /// Tells ``Windows``.
  var onClose: (PlayerWindowController) -> Void = { _ in }
  var onFront: (PlayerWindowController) -> Void = { _ in }

  private var isShown = false
  /// The shape that the window has now. Nil for one that the viewer can give any shape.
  private var shape: CGSize?
  /// The item that the window took its shape from. A stream changes its size as it plays.
  private var shaped: PlaybackQueue.Item.ID?
  /// Whether the viewer chose the size of this window.
  private var hasOwnSize = false
  private var sizedForMusic = false
  private var beforeMini: CGRect?
  private var waiting: Task<Void, Never>?
  private var pinchStart: CGFloat?
  private var pinch: Pinch?
  private var detents: Detents?
  private var playsAfterDock = false
  /// The size before the side panel needed more, and the size that it got.
  private var grown: (from: CGSize, to: CGSize)?

  /// The window of music is a small panel around the cover.
  static let musicSize = CGSize(width: 400, height: 460)
  private static let emptySize = CGSize(width: 960, height: 540)

  init(session: Session) {
    self.session = session
    window = PlayerWindow(size: Self.emptySize)
    super.init()
    session.window = self
    window.delegate = self
    let view = NSHostingView(rootView: PlayerScreen(session: session))
    // The window decides its size, and not the views in it.
    view.sizingOptions = []
    window.contentView = view
    window.onKey = { [weak self] in self?.press($0) ?? false }
    window.onCopy = { [weak session] in Task { await session?.copy() } }
    window.onFocusChanged = { [weak session] held in session?.chrome.hold(.keyboard, held) }
    window.onControlKey = { [weak session] in session?.chrome.show(longer: true) }
    window.onEnlarge = { [weak self] in self?.resize(to: .larger) }
    session.player.pictureInPicture.onReturn = { [weak self] in self?.comeBack() }
    session.player.pictureInPicture.onFailure = { [weak session] _ in
      session?.notices.show("pip.remove", String(localized: .macPictureInPictureIsNotAvailableNow))
    }
    session.chrome.changed = { [weak self] in self?.chromeChanged($0) }
    follow(self) {
      Shape($0.session)
    } _: { controller, shape in
      controller.adapt(to: shape)
    }
    follow(self) {
      $0.session.panel != nil
    } _: { controller, hasPanel in
      controller.makeRoom(forPanel: hasPanel)
    }
  }

  // MARK: Showing it

  /// What decides the shape of the window.
  private struct Shape: Equatable {
    var picture: CGSize?
    var isMusic: Bool
    var hasFailed: Bool

    init(_ session: Session) {
      picture = session.pictureSize
      isMusic = session.isMusic
      hasFailed = session.failure != nil
    }
  }

  /// Show the window once it knows its shape, so that it does not jump. A slow source gets a
  /// window anyway, which says that it loads.
  func showWhenReady() {
    waiting = Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(500))
      if !Task.isCancelled { self?.show() }
    }
  }

  private func show() {
    waiting?.cancel()
    guard !isShown else { return window.makeKeyAndOrderFront(nil) }
    isShown = true
    if let screen = NSScreen.main?.visibleFrame, shape == nil {
      window.setFrame(
        WindowGeometry.center(
          window.frame.size, on: CGPoint(x: screen.midX, y: screen.midY), in: screen),
        display: false)
    }
    Windows.shared.arrange(window)
    window.makeKeyAndOrderFront(nil)
    titleChanged()
    if session.preferences.startsInFullScreen, !session.isMusic { window.toggleFullScreen(nil) }
  }

  func bringToFront() {
    if window.isMiniaturized { window.deminiaturize(nil) }
    show()
  }

  /// The viewer wants the film back from the small window, which is above other applications.
  private func comeBack() {
    NSApp.activate()
    bringToFront()
    // The system can refuse to put this application in front of the one that is used now.
    window.orderFrontRegardless()
  }

  /// Let the viewer see the window, and leave the keyboard to the application that has it.
  func showQuietly() {
    if window.isMiniaturized { window.deminiaturize(nil) }
    window.orderFrontRegardless()
  }

  private func adapt(to new: Shape) {
    if session.isMiniPlayer && (!new.isMusic || new.hasFailed) { toggleMiniPlayer() }
    if let picture = new.picture, picture.width > 0, picture.height > 0 {
      take(picture)
    } else if new.isMusic {
      takeMusic()
    } else if !new.hasFailed {
      return
    }
    // Something can be seen now, even if it is only the reason why there is no film.
    // The next film of a playlist does not come in front of what somebody does elsewhere.
    if !isShown, session.player.status != .idle { show() }
  }

  private var screen: CGRect {
    (window.screen ?? NSScreen.main)?.visibleFrame ?? CGRect(x: 0, y: 0, width: 1440, height: 900)
  }

  private func take(_ picture: CGSize) {
    guard shape != picture else { return }
    let isFirst = shape == nil
    let item = session.queue.currentItem?.id
    let isNew = item != shaped
    shaped = item
    shape = picture
    sizedForMusic = false
    grown = nil
    guard !session.isFullScreen else { return }
    applyLimits()
    var frame: CGRect
    if isFirst, !hasOwnSize {
      frame = WindowGeometry.opening(picture, screen: screen)
      // A slow source has a window already, and the viewer may have moved it.
      if isShown {
        frame = WindowGeometry.center(frame.size, on: window.frame.center, in: screen)
      }
    } else {
      frame = WindowGeometry.reshape(
        window.frame, to: picture, growing: isNew && !hasOwnSize, screen: screen)
    }
    place(frame, animated: isShown)
  }

  private func takeMusic() {
    guard !sizedForMusic else { return }
    shape = nil
    grown = nil
    guard !session.isFullScreen else { return }
    sizedForMusic = true
    // This also ends the fixed shape.
    window.contentResizeIncrements = CGSize(width: 1, height: 1)
    window.contentMinSize = least
    let middle = isShown ? window.frame.center : screen.center
    place(WindowGeometry.center(Self.musicSize, on: middle, in: screen), animated: isShown)
  }

  private var windowShape: CGSize? {
    shape.map {
      WindowGeometry.windowShape(for: $0, hasPanel: session.panel != nil, in: screen.size)
    }
  }

  /// The smallest size that the window can have now.
  private var least: CGSize {
    WindowGeometry.minimum(for: windowShape, hasPanel: session.panel != nil)
  }

  private func applyLimits() {
    window.contentMinSize = least
    if let windowShape { window.contentAspectRatio = windowShape }
  }

  /// Give the window a frame that has room for everything in it.
  private func place(_ frame: CGRect, animated: Bool = true) {
    var frame = frame
    let size = CGSize(
      width: max(frame.width, least.width), height: max(frame.height, least.height))
    if size != frame.size {
      frame = WindowGeometry.center(size, on: frame.center, in: screen)
    }
    window.setFrame(frame, display: true, animate: animated && !reducesMotion)
  }

  /// The side panel never covers the controls. A window that is too small for both grows, and
  /// goes back after that unless it got another size in the meantime.
  private func makeRoom(forPanel hasPanel: Bool) {
    if session.isMiniPlayer {
      guard hasPanel else { return }
      toggleMiniPlayer()
    }
    guard !session.isFullScreen else { return }
    let size = window.frame.size
    applyLimits()
    if hasPanel, size.width < least.width || size.height < least.height {
      place(window.frame)
      grown = (size, window.frame.size)
    } else if !hasPanel, let grown {
      self.grown = nil
      guard grown.to == size else { return }
      place(WindowGeometry.center(grown.from, on: window.frame.center, in: screen))
    }
  }

  private var reducesMotion: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

  func titleChanged() {
    window.title = session.isPrivate ? String(localized: .macPrivateWindow) : session.title
    let file = session.url.flatMap { $0.isFileURL ? $0 : nil }
    // Shows the icon of the file, and its folders with the Command key.
    window.representedURL = session.isPrivate ? nil : file
  }

  func floatingChanged() {
    window.level = session.floats || session.isMiniPlayer ? .floating : .normal
  }

  func toggleMiniPlayer() {
    if let original = beforeMini {
      session.scrubbing.end()
      beforeMini = nil
      session.isMiniPlayer = false
      window.titleVisibility = .visible
      window.styleMask.insert(.resizable)
      window.contentMinSize = least
      window.setFrame(
        WindowGeometry.center(original.size, on: original.center, in: screen), display: true)
    } else {
      guard session.isMusic, !session.isFullScreen, session.failure == nil else { return }
      session.scrubbing.end()
      session.panel = nil
      beforeMini = window.frame
      session.isMiniPlayer = true
      window.titleVisibility = .hidden
      let size = MiniPlayer.size
      window.contentMinSize = size
      window.styleMask.remove(.resizable)
      window.setFrame(
        WindowGeometry.center(size, on: window.frame.center, in: screen), display: true)
    }
    floatingChanged()
  }

  // MARK: The size

  enum Size {
    case half, actual, double, fit, larger, smaller

    /// The sizes that a pinch rests at, each with its symbol and its name.
    static let stops: [(size: Size, symbol: String, name: String)] = [
      (.half, "minus.magnifyingglass", String(localized: .macHalfSize)),
      (.actual, "1.magnifyingglass", String(localized: .macActualSize)),
      (.double, "plus.magnifyingglass", String(localized: .macDoubleSize)),
      (.fit, "arrow.up.left.and.arrow.down.right", String(localized: .macFitsTheScreen)),
    ]
  }

  /// The room for the picture.
  var size: CGSize { window.contentView?.bounds.size ?? .zero }

  private func width(of size: Size) -> CGFloat {
    let picture = shape ?? window.frame.size
    return switch size {
    case .half: picture.width / 2
    case .actual: picture.width
    case .double: picture.width * 2
    case .fit:
      WindowGeometry.largestWindow(for: picture, hasPanel: session.panel != nil, in: screen.size)
        .width
    case .larger: window.frame.width * 1.15
    case .smaller: window.frame.width / 1.15
    }
  }

  func resize(to size: Size) {
    if !session.isFullScreen && !session.isMiniPlayer { resize(toWidth: width(of: size)) }
  }

  private func resize(toWidth width: CGFloat) {
    let picture = shape ?? window.frame.size
    hasOwnSize = true
    let frame = WindowGeometry.resize(window.frame, width: width, picture: picture, screen: screen)
    place(frame)
  }

  /// Between as large as the screen and the size of a new window. In full screen, the black
  /// bars go away and come back, and a larger picture is whole again.
  func toggleSize() {
    guard let shape else { return }
    if session.picture.zoom > 1 { return session.zoom(to: 1) }
    if session.isFullScreen { return session.toggleFilling() }
    let most = width(of: .fit)
    resize(
      toWidth: abs(window.frame.width - most) < 2
        ? WindowGeometry.opening(shape, screen: screen).width : most)
  }

  /// Two fingers make the window larger or smaller. In full screen they do it with the picture.
  func pinch(_ event: NSEvent, at point: UnitPoint) {
    if session.isFullScreen { return pinchPicture(event, at: point) }
    switch event.phase {
    case .began:
      pinchStart = window.frame.width
      // A window moves further than the fingers do.
      detents = Detents(scale: 1 / 3)
    case .changed:
      guard let width = pinchStart, var detents else { return }
      let picture = shape ?? window.frame.size
      let most = self.width(of: .fit)
      let least = min(least.width, most)
      let wanted = min(max(width * (1 + event.magnification), least), most)
      pinchStart = wanted
      hasOwnSize = true
      let sizes =
        shape == nil
        ? []
        : Size.stops.map { ($0, self.width(of: $0.size)) }
          .filter { $0.1 >= least && $0.1 <= most }
      let rest = detents.move(
        to: wanted, at: event.timestamp, stops: sizes.map { Double($0.1) }, isFree: NSEvent.isFree)
      self.detents = detents
      place(
        WindowGeometry.resize(window.frame, width: rest.value, picture: picture, screen: screen),
        animated: false)
      if rest.arrives, let size = sizes.first(where: { $0.1 == rest.value })?.0 {
        session.notices.show(size.symbol, size.name)
        Haptics.align(session.preferences)
      }
    default:
      pinchStart = nil
      detents = nil
    }
  }

  private func pinchPicture(_ event: NSEvent, at point: UnitPoint) {
    if event.phase == .began { pinch = Pinch(zoom: session.picture.zoom, at: event.timestamp) }
    // The fingers may have begun before the window filled the screen.
    guard var pinch, shape != nil else { return }
    let step = pinch.move(
      by: event.magnification, at: event.timestamp, filling: session.fillingZoom,
      isFree: NSEvent.isFree)
    let isOver = event.phase == .ended || event.phase == .cancelled
    self.pinch = isOver ? nil : pinch
    switch step {
    case .nothing: break
    case .leaves:
      self.pinch = nil
      window.toggleFullScreen(nil)
    case .zooms(let zoom, let arrives):
      session.zoom(to: zoom, around: point)
      if arrives { Haptics.align(session.preferences) }
    }
  }

  // MARK: Controls and keys

  func toggleFullScreen() {
    if session.isMiniPlayer { toggleMiniPlayer() }
    window.toggleFullScreen(nil)
  }

  private func chromeChanged(_ isVisible: Bool) {
    // In full screen the system shows the bar together with the menus.
    window.showTitleBar(isVisible || session.isFullScreen, animated: !reducesMotion)
    guard !isVisible, window.isKeyWindow else { return }
    if window.frame.contains(NSEvent.mouseLocation) { NSCursor.setHiddenUntilMouseMoves(true) }
    // Otherwise the space bar would press a button that nobody sees.
    if session.panel == nil { _ = window.makeFirstResponder(nil) }
  }

  private func press(_ event: NSEvent) -> Bool {
    guard let key = event.charactersIgnoringModifiers else { return false }
    var action = session.preferences.keys.action(key, modifiers: event.modifierFlags)
    // Arabic, Russian and other keyboards have the Latin letters with the Command key.
    if action == nil, !key.utf8.allSatisfy({ $0 < 0x80 }),
      let latin = event.characters(byApplyingModifiers: .command)
    {
      action = session.preferences.keys.action(latin, modifiers: event.modifierFlags)
    }
    guard let action else { return false }
    if !event.isARepeat || action.repeats { session.perform(action) }
    return true
  }

  // MARK: What the window tells

  func windowDidBecomeMain(_ notification: Notification) { onFront(self) }

  func windowDidBecomeKey(_ notification: Notification) { onFront(self) }

  /// Close the window, or give up one that nobody saw yet.
  func discard() { isShown ? window.close() : end() }

  func windowWillClose(_ notification: Notification) { end() }

  private func end() {
    waiting?.cancel()
    session.close()
    onClose(self)
  }

  func windowDidEndLiveResize(_ notification: Notification) { hasOwnSize = true }

  func windowDidMiniaturize(_ notification: Notification) {
    // The small window goes on with the film.
    let pauses = session.preferences.pausesInDock && !session.player.pictureInPicture.isActive
    playsAfterDock = pauses && session.isPlaying
    session.scrubbing.end(resuming: !pauses)
    if playsAfterDock { session.player.pause() }
  }

  func cancelDockResume() { playsAfterDock = false }

  func windowDidDeminiaturize(_ notification: Notification) {
    if playsAfterDock { session.player.play() }
    playsAfterDock = false
  }

  func windowDidChangeScreen(_ notification: Notification) {
    guard isShown, !session.isFullScreen, !session.isMiniPlayer, window.screen != nil else {
      return
    }
    let frame = window.frame
    let previous = window.contentAspectRatio
    applyLimits()
    let tooLarge = frame.width > screen.width || frame.height > screen.height
    guard tooLarge || previous != window.contentAspectRatio else { return }
    if let shape {
      place(WindowGeometry.reshape(frame, to: shape, screen: screen), animated: false)
    } else {
      place(WindowGeometry.center(frame.size, on: frame.center, in: screen), animated: false)
    }
  }

  /// The green button makes the window as large as the screen allows.
  func windowWillUseStandardFrame(_ window: NSWindow, defaultFrame: NSRect) -> NSRect {
    guard let shape else { return defaultFrame }
    let size = WindowGeometry.largestWindow(
      for: shape, hasPanel: session.panel != nil, in: defaultFrame.size)
    return WindowGeometry.center(size, on: defaultFrame.center, in: defaultFrame)
  }

  func windowWillEnterFullScreen(_ notification: Notification) {
    // A fixed shape would not fill the screen.
    window.contentResizeIncrements = CGSize(width: 1, height: 1)
    window.contentMinSize = WindowGeometry.least
    session.isFullScreen = true
    window.showTitleBar(true, animated: false)
  }

  func windowDidFailToEnterFullScreen(_ window: NSWindow) { leftFullScreen() }

  func windowWillExitFullScreen(_ notification: Notification) { session.chrome.show() }

  func windowDidExitFullScreen(_ notification: Notification) { leftFullScreen() }

  private func leftFullScreen() {
    session.isFullScreen = false
    window.showTitleBar(session.chrome.isVisible, animated: false)
    if session.isMusic {
      takeMusic()
    } else if let shape {
      applyLimits()
      // Another film may have come in the meantime.
      let frame = WindowGeometry.reshape(window.frame, to: shape, screen: screen)
      if abs(frame.width - window.frame.width) > 1 || abs(frame.height - window.frame.height) > 1 {
        place(frame)
      }
    }
    // Or the side panel came or went.
    makeRoom(forPanel: session.panel != nil)
  }
}

extension CGRect {
  nonisolated var center: CGPoint { CGPoint(x: midX, y: midY) }
}
