import AVKit
import Observation

/// Shows a player in a small window above other applications.
///
/// It needs a ``PlayerView`` on the screen to start from. On Apple TV only
/// ``PlaybackRoute/system`` can do it.
@MainActor @Observable
public final class PictureInPicture: NSObject {
  /// Whether the small window is there, or comes back with the next picture.
  public private(set) var isActive = false
  /// Whether it can start now.
  public var isPossible: Bool {
    isReady && showsPicture && player?.pictureSize.map { $0.width > 0 && $0.height > 0 } == true
  }
  /// What the system says about it. That is also true for an empty layer. It opens an empty
  /// window for that, and on a Mac it can stop the application.
  private var isReady = false
  /// Whether there is a picture on the layer.
  private var showsPicture = false
  /// Whether this device can do it at all.
  public static var isSupported: Bool {
    AVPictureInPictureController.isPictureInPictureSupported()
  }

  /// The viewer pressed the button that goes back from the small window. Show the view that
  /// it came from here, for example by bringing its window to the front.
  @ObservationIgnored public var onReturn: (@MainActor () -> Void)?
  /// The system could not open the small window. The picture stays where it was.
  @ObservationIgnored public var onFailure: (@MainActor (any Error) -> Void)?

  @ObservationIgnored weak var player: Player?
  @ObservationIgnored private var controller: AVPictureInPictureController?
  @ObservationIgnored private var possibility: NSKeyValueObservation?
  @ObservationIgnored private(set) var layer: CALayer?
  @ObservationIgnored private var showing: (any NSObjectProtocol)?
  /// The one before, until its window is gone. The system mixes two of them up.
  @ObservationIgnored private var last: (AVPictureInPictureController, NSKeyValueObservation?)?
  /// Where the window of this controller is on its way. What it says about its size is late
  /// once it closes.
  private enum Phase { case closed, opening, open, closing }
  /// Whether the window closes only to open again with another layer.
  @ObservationIgnored private var isMoving = false
  @ObservationIgnored private var phase = Phase.closed
  /// The layer of a window that is closing.
  @ObservationIgnored private var held: CALayer?
  /// Whether the application closes it, and not the viewer.
  @ObservationIgnored private var isStopped = false
  #if os(macOS)
    /// The window of this player. Another one can have its own.
    @ObservationIgnored private weak var window: NSWindow?
    @ObservationIgnored private var others: [NSWindow] = []
    /// What the window shows next, once there is a picture.
    @ObservationIgnored private var successor: AVSampleBufferDisplayLayer?
    @ObservationIgnored private var resizing: (any NSObjectProtocol)?
    /// When a window of this application closed. The part of the system that has them can
    /// crash if the next one comes at the same moment, and then stays away for minutes.
    private static var lastClosed = ContinuousClock.now - pause
    private static let pause = Duration.milliseconds(300)
  #endif
  override init() { super.init() }

  /// Open the small window. This does nothing if ``isPossible`` is false or the window is there.
  public func start() {
    guard isPossible, phase == .closed, last == nil else { return }
    #if os(macOS)
      let pause = Self.pause - (.now - Self.lastClosed)
      guard pause <= .zero else { return start(after: pause) }
    #endif
    phase = .opening
    controller?.startPictureInPicture()
    #if os(macOS)
      expectWindow()
    #endif
  }

  /// Close the small window. This does not call ``onReturn``.
  public func stop() {
    // Between two layers there is no window to close, only one that would come back.
    guard phase != .closed else { return end() }
    isStopped = true
    controller?.stopPictureInPicture()
    #if os(macOS)
      expectEnd()
    #endif
  }

  /// Close the small window if ``isActive`` is true, and open it if not.
  public func toggle() { isActive ? stop() : start() }

  private func end() {
    phase = .closed
    guard isActive else { return }
    isActive = false
    player?.pictureInPictureChanged()
  }

  /// Show this in place of the last one, if there is a view to take it from. The window
  /// stays open.
  func follow(_ surface: Surface?) { if layer != nil { attach(surface) } }

  /// Take the picture from here from now on.
  func attach(_ surface: Surface?) {
    #if os(macOS)
      successor = nil
    #endif
    guard Self.isSupported, surface?.layer !== layer else { return }
    #if os(tvOS)
      // The window stays empty for a layer that gets samples.
      guard case .system = surface else {
        detach()
        return
      }
    #endif
    #if os(macOS)
      // The window that is open goes on with the next layer as soon as that has a picture.
      if phase != .closed, case .samples(let next) = surface,
        layer is AVSampleBufferDisplayLayer
      {
        successor = next
        watch(next)
        return
      }
      // A controller whose window is closed does not learn how large the picture of another
      // layer is. It then opens a window of the wrong size, or stops the application for a
      // live stream. So every layer gets a controller of its own.
      letGo()
    #else
      // AVKit raises an exception at the end of a controller that had a layer of AVPlayer
      // first and one that gets samples after that.
      if case .samples = surface, layer is AVPlayerLayer { detach() }
    #endif
    let before = layer
    layer = surface?.layer
    let source: AVPictureInPictureController.ContentSource
    switch surface {
    case .samples(let layer):
      source = .init(sampleBufferDisplayLayer: layer, playbackDelegate: self)
    case .system(let layer): source = .init(playerLayer: layer)
    case nil:
      detach()
      return
    }
    if let controller {
      controller.contentSource = source
      before.map(putBack)
    } else {
      let controller = AVPictureInPictureController(contentSource: source)
      controller.delegate = self
      #if os(iOS)
        controller.canStartPictureInPictureAutomaticallyFromInline = true
      #endif
      possibility = controller.observe(\.isPictureInPicturePossible, options: [.initial, .new]) {
        [weak self] controller, change in
        let isPossible = change.newValue ?? false
        let id = ObjectIdentifier(controller)
        Task { @MainActor in
          guard let self, self.controller.map(ObjectIdentifier.init) == id else { return }
          self.isReady = isPossible
          self.comeBack()
        }
      }
      self.controller = controller
    }
    watch(surface)
    update()
  }

  private func watch(_ surface: Surface?) {
    if case .samples(let layer) = surface { return watch(layer) }
    endWatch()
    // The system waits for the picture of any other layer by itself.
    showsPicture = surface != nil
  }

  private func watch(_ layer: AVSampleBufferDisplayLayer) {
    endWatch()
    showing = NotificationCenter.default.addObserver(
      forName: .AVSampleBufferDisplayLayerReadyForDisplayDidChange, object: layer, queue: .main
    ) { [weak self] _ in
      MainActor.assumeIsolated { self?.pictureChanged() }
    }
    pictureChanged()
  }

  private func endWatch() {
    showing.map(NotificationCenter.default.removeObserver)
    showing = nil
  }

  private func pictureChanged() {
    #if os(macOS)
      if let successor, successor.isReadyForDisplay { goOn(with: successor) }
    #endif
    if let layer = layer as? AVSampleBufferDisplayLayer { showsPicture = layer.isReadyForDisplay }
    #if os(macOS)
      // Replacing a paused picture can restore the inline size inside the small window.
      if phase == .open, showsPicture, let layer {
        layer.setNeedsLayout()
        // AVKit finishes moving the replacement surface after the ready notification.
        Task { [weak self, weak layer] in
          try? await Task.sleep(for: .milliseconds(50))
          guard let self, phase == .open, self.layer === layer else { return }
          layer?.setNeedsLayout()
        }
      }
    #endif
    comeBack()
  }

  private func detach() {
    letGo()
    end()
  }

  /// Leave the layer. What the viewer wanted stays.
  private func letGo() {
    possibility = nil
    // It can close at once, and must not be the current one then.
    let old = controller
    controller = nil
    if phase == .closed {
      letLoose()
      layer.map(putBack)
    } else {
      layer.map(hold)
    }
    if let old {
      if phase != .closed {
        close(old)
      } else {
        #if os(macOS)
          free(old)
        #endif
      }
    }
    endWatch()
    showsPicture = false
    layer = nil
    #if os(macOS)
      leaveWindow()
      (successor, isMoving) = (nil, false)
    #endif
    isReady = false
    phase = .closed
  }

  private func close(_ controller: AVPictureInPictureController) {
    let id = ObjectIdentifier(controller)
    #if os(macOS)
      // It can miss a stop, and says that it is no longer active before the window is gone.
      // Without a source it closes, and tells when it did. A window that opens or closes has
      // to arrive first, or the system crashes.
      last = (controller, nil)
      if phase == .open { free(controller) }
    #else
      let watch = controller.observe(\.isPictureInPictureActive, options: .new) {
        [weak self] _, change in
        if change.newValue == false { Task { @MainActor in self?.closed(id) } }
      }
      last = (controller, watch)
      controller.stopPictureInPicture()
    #endif
    Task { [weak self] in
      // It says nothing if it never opened.
      try? await Task.sleep(for: .seconds(2))
      self?.closed(id)
    }
  }

  private func closed(_ id: ObjectIdentifier) {
    guard let controller = last?.0, ObjectIdentifier(controller) == id else { return }
    last = nil
    letLoose()
    #if os(macOS)
      // It still has work to do after this.
      Task { free(controller) }
    #endif
    comeBack()
  }

  /// Open the window again after a change of the layer closed it.
  private func comeBack() { if isActive { start() } }

  /// Give the layer the size that it has in its view.
  private func putBack(_ layer: CALayer) {
    #if os(macOS)
      layer.leaveSmallWindow()
      // A picture that is turned or cut has a size of its own in the view.
      (layer.superlayer?.delegate as? NSView)?.needsLayout = true
    #endif
  }

  /// Give the layer its size in the view, and keep that until the window is gone. The system
  /// can crash if the picture changes its size while its window closes.
  private func hold(_ layer: CALayer) {
    guard held !== layer else { return }
    letLoose()
    putBack(layer)
    #if os(macOS)
      (layer.superlayer?.delegate as? NSView)?.layoutSubtreeIfNeeded()
      layer.holdSize()
      held = layer
    #endif
  }

  private func letLoose() {
    held.map(putBack)
    held = nil
  }

  /// The window asks again how long the source is and whether it plays.
  func update() {
    if isActive, player?.hasOnlySound == true { stop() }
    controller?.requiresLinearPlayback = isLinear
    controller?.invalidatePlaybackState()
    comeBack()
  }

  /// Whether there is no other place to go to: in a broadcast, and in a break.
  private var isLinear: Bool { player?.timeline == nil || player?.interstitial != nil }
}

extension PictureInPicture: @MainActor AVPictureInPictureControllerDelegate {
  public func pictureInPictureControllerWillStartPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    guard controller === self.controller else { return }
    (phase, isStopped, isActive) = (.opening, false, true)
    #if os(macOS)
      followWindow()
    #endif
    player?.pictureInPictureChanged()
  }

  public func pictureInPictureControllerDidStartPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    #if os(macOS)
      if controller === last?.0 { free(controller) }
    #endif
    guard controller === self.controller else { return }
    phase = .open
    #if os(macOS)
      // Somebody closed it while it opened.
      if isStopped { return stop() }
      fitWindow()
      pictureChanged()
    #endif
  }

  public func pictureInPictureControllerWillStopPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    guard controller === self.controller else { return }
    phase = .closing
    // Later than this, the window server draws the layer while it changes.
    guard !isMoving, let layer else { return }
    #if os(macOS)
      holdForReturn(layer)
    #else
      hold(layer)
    #endif
  }

  public func pictureInPictureControllerDidStopPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    #if os(macOS)
      Self.lastClosed = .now
    #endif
    guard controller === self.controller else { return closed(ObjectIdentifier(controller)) }
    #if os(macOS)
      moved()
    #else
      end()
    #endif
  }

  public func pictureInPictureController(
    _ controller: AVPictureInPictureController,
    restoreUserInterfaceForPictureInPictureStopWithCompletionHandler restored:
      @escaping (Bool) -> Void
  ) {
    if controller === self.controller, !isStopped, !isMoving { onReturn?() }
    restored(true)
  }

  public func pictureInPictureController(
    _ controller: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: any Error
  ) {
    guard controller === self.controller else { return closed(ObjectIdentifier(controller)) }
    layer.map(putBack)
    #if os(macOS)
      leaveWindow()
    #endif
    end()
    onFailure?(error)
  }
}

extension PictureInPicture: @MainActor AVPictureInPictureSampleBufferPlaybackDelegate {
  public func pictureInPictureController(
    _ controller: AVPictureInPictureController, setPlaying playing: Bool
  ) {
    // A window that closes for the next one also asks for a pause.
    guard controller === self.controller else { return }
    playing ? player?.play() : player?.pause()
  }

  public func pictureInPictureControllerTimeRangeForPlayback(
    _ controller: AVPictureInPictureController
  ) -> CMTimeRange {
    guard !isLinear, let timeline = player?.timeline else {
      return CMTimeRange(start: .zero, duration: .positiveInfinity)
    }
    let range = timeline.seekableRange
    // The window compares this with the clock of the layer.
    let offset = player?.clockOffset ?? 0
    return CMTimeRange(
      start: CMTime(seconds: offset + range.lowerBound, preferredTimescale: 90_000),
      end: CMTime(seconds: offset + range.upperBound, preferredTimescale: 90_000))
  }

  public func pictureInPictureControllerIsPlaybackPaused(
    _ controller: AVPictureInPictureController
  ) -> Bool { player?.isPlaying != true }

  public func pictureInPictureController(
    _ controller: AVPictureInPictureController, didTransitionToRenderSize size: CMVideoDimensions
  ) {
    #if os(macOS)
      guard controller === self.controller else { return }
      fitWindow()
    #endif
  }

  public func pictureInPictureController(
    _ controller: AVPictureInPictureController, skipByInterval interval: CMTime
  ) async {
    guard !isLinear, let player, interval.isNumeric else { return }
    try? await player.seek(to: player.currentTime + interval.seconds)
  }
}

#if os(macOS)
  extension PictureInPicture {
    private func holdForReturn(_ source: CALayer) {
      guard #available(macOS 27, *), let panel = window, panel.isVisible,
        let content = panel.contentView, let layer = source as? AVSampleBufferDisplayLayer,
        controller?.contentSource?.sampleBufferDisplayLayer === layer
      else { return hold(source) }

      CATransaction.begin()
      CATransaction.setDisableActions(true)
      defer { CATransaction.commit() }
      hold(layer)
      // AVKit returns to the visible picture, excluding any letterboxing. Resize its
      // local host and the video together before the system starts the animation.
      if layer.affineTransform().isIdentity, !layer.bounds.isEmpty {
        if layer.videoGravity == .resizeAspect, let picture = player?.pictureSize,
          picture.width > 0, picture.height > 0
        {
          let size = AVMakeRect(aspectRatio: picture, insideRect: layer.bounds).size
          layer.enterSmallWindow(size)
        }
        if content.bounds.size != layer.bounds.size {
          panel.setContentSize(layer.bounds.size)
          panel.layoutIfNeeded()
        }
      }
      clearEmptyBackdrop(in: content)
    }

    /// The window shows as many points of the layer as it has itself, so the layer has to be
    /// as large as the window. Otherwise it shows a corner of the picture.
    ///
    /// AVKit does this for a layer of AVPlayer. For a layer that gets samples it only tells
    /// how large the picture was in its view. But it has a window here that is as large as
    /// the one on the screen, which belongs to the system.
    private func fitWindow() {
      guard phase != .closed, let layer = layer as? AVSampleBufferDisplayLayer,
        controller?.contentSource?.sampleBufferDisplayLayer === layer
      else { return }
      // AVKit can repaint the backdrop on the last resize. Keep the held video size.
      if phase == .closing {
        if let content = window?.contentView { clearEmptyBackdrop(in: content) }
        return
      }
      if window == nil {
        let all = Self.windows.filter(\.isVisible)
        let candidates = all.filter { !others.contains($0) }
        window = candidates.count == 1 ? candidates.first : (all.count == 1 ? all.first : nil)
      }
      guard let content = window?.contentView else { return }
      let size = content.bounds.size
      guard size.width > 0, size.height > 0 else { return }
      layer.enterSmallWindow(size)
      clearEmptyBackdrop(in: content)
    }

    /// On macOS 27 the empty backdrop over sample video can keep the inline size after
    /// a resize. Leave the video, controls and any actual overlay content untouched.
    private func clearEmptyBackdrop(in content: NSView) {
      guard #available(macOS 27, *),
        content.subviews.count == 1, let root = content.subviews.first,
        root.subviews.count == 1, let host = root.subviews.first,
        host.subviews.count == 1, let backdrop = host.subviews.first?.layer,
        let layers = host.layer?.sublayers, layers.count == 2, layers.last === backdrop,
        backdrop.contents == nil, backdrop.sublayers?.isEmpty != false,
        let color = backdrop.backgroundColor,
        NSColor(cgColor: color)?.usingColorSpace(.deviceRGB)?.brightnessComponent == 0
      else { return }
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      backdrop.backgroundColor = nil
      CATransaction.commit()
    }

    /// Close the window, and open it again with this layer. Only a new window knows the size
    /// of the next picture.
    private func goOn(with next: AVSampleBufferDisplayLayer) {
      guard phase == .open, let controller else { return }
      (phase, isMoving, isStopped) = (.closing, true, false)
      layer.map(hold)
      layer = next
      successor = nil
      free(controller)
      Task { [weak self] in
        try? await Task.sleep(for: .seconds(2))
        guard let self, isMoving, controller === self.controller else { return }
        moved()
      }
    }

    /// The window is closed. Somebody who wants to see it gets the next one.
    private func moved() {
      let goesOn = isMoving && !isStopped
      isMoving = false
      phase = .closed
      leaveWindow()
      letLoose()
      if !goesOn { end() }
      // The controller still has work to do after this.
      Task { [weak self, controller] in
        guard let self, phase == .closed, controller === self.controller else { return }
        renew()
      }
    }

    /// Open the window when some time has passed.
    private func start(after pause: Duration) {
      if !isActive {
        isActive = true
        player?.pictureInPictureChanged()
      }
      Task { [weak self] in
        try? await Task.sleep(for: pause)
        self?.comeBack()
      }
    }

    /// The part of the system that has the window can be away for minutes. It says nothing
    /// then, and the picture would be nowhere.
    private func expectWindow() {
      guard let id = controller.map(ObjectIdentifier.init) else { return }
      Task { [weak self] in
        try? await Task.sleep(for: .seconds(5))
        guard let self, phase == .opening, controller.map(ObjectIdentifier.init) == id else {
          return
        }
        // Nothing is open, so there is nothing to wait for.
        controller?.stopPictureInPicture()
        end()
        renew()
        onFailure?(PlaybackError(.unsupported, "The system did not open the window."))
      }
    }

    /// AVKit can miss a stop when the picture is gone already.
    private func expectEnd() {
      guard let id = controller.map(ObjectIdentifier.init) else { return }
      Task { [weak self] in
        try? await Task.sleep(for: .milliseconds(250))
        guard let self, isStopped, phase == .open,
          controller.map(ObjectIdentifier.init) == id
        else { return }
        renew()
        end()
      }
    }

    /// Take the layer from a controller. AVKit notes on a layer what belongs to it, and does
    /// not own that. The next controller of the layer would find what is gone, and crash.
    private func free(_ controller: AVPictureInPictureController) {
      controller.contentSource = nil
    }

    /// Make a controller that can open the window again, with the layer that is there now.
    private func renew() {
      guard let layer = successor ?? layer else { return }
      letGo()
      if let layer = layer as? AVSampleBufferDisplayLayer {
        attach(.samples(layer))
      } else if let layer = layer as? AVPlayerLayer {
        attach(.system(layer))
      }
    }

    private func followWindow() {
      leaveWindow()
      others = Self.windows
      resizing = NotificationCenter.default.addObserver(
        forName: NSWindow.didResizeNotification, object: nil, queue: .main
      ) { [weak self] notification in
        guard let panel = notification.object as? NSWindow else { return }
        MainActor.assumeIsolated {
          guard let self, panel.isSmallWindow,
            self.window == nil || self.window === panel
          else { return }
          self.fitWindow()
          Task { @MainActor [weak self, weak panel] in
            guard let self, let panel, self.window === panel else { return }
            self.fitWindow()
          }
        }
      }
    }

    private func leaveWindow() {
      resizing.map(NotificationCenter.default.removeObserver)
      resizing = nil
      window = nil
      others = []
    }

    private static var windows: [NSWindow] { NSApp?.windows.filter(\.isSmallWindow) ?? [] }
  }

  extension NSWindow {
    fileprivate var isSmallWindow: Bool { className.contains("PIPPanel") }
  }
#endif
