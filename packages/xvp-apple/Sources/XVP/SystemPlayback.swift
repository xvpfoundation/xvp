import AVKit
import Observation

#if os(macOS)
  import AppKit
#endif

/// Player-owned delegate so replacing a view or reconnecting the input keeps the same PiP source.
@MainActor @Observable
final class SamplePictureInPicture: NSObject, @MainActor AVPictureInPictureControllerDelegate,
  @MainActor AVPictureInPictureSampleBufferPlaybackDelegate
{
  @ObservationIgnored private(set) weak var player: XVPPlayer?
  private(set) var active = false
  private(set) var transitioning = false
  var failure: String?
  private(set) var controller: AVPictureInPictureController?
  init(player: XVPPlayer, layer: AVSampleBufferDisplayLayer) {
    self.player = player
    super.init()
    if AVPictureInPictureController.isPictureInPictureSupported() {
      let source = AVPictureInPictureController.ContentSource(
        sampleBufferDisplayLayer: layer, playbackDelegate: self)
      controller = AVPictureInPictureController(contentSource: source)
      controller?.delegate = self
      update()
    }
  }

  func update() {
    controller?.requiresLinearPlayback = player?.seekableRange == nil
    controller?.invalidatePlaybackState()
  }

  // A view can outlive its source during a transition. Late PiP callbacks
  // must never control the next item opened by this player.
  func invalidate() {
    player = nil
    controller?.stopPictureInPicture()
  }

  func toggle() {
    guard player != nil, !transitioning else { return }
    failure = nil
    guard let controller else {
      failure = "Picture in Picture is unavailable on this device."
      return
    }
    if controller.isPictureInPictureActive {
      transitioning = true
      controller.stopPictureInPicture()
    } else if controller.isPictureInPicturePossible {
      transitioning = true
      controller.startPictureInPicture()
    } else {
      failure = "Picture in Picture is unavailable right now. Try again once the video is playing."
    }
  }

  func pictureInPictureControllerWillStartPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    transitioning = true
  }

  func pictureInPictureControllerWillStopPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    transitioning = true
  }

  func pictureInPictureControllerDidStartPictureInPicture(
    _ controller: AVPictureInPictureController
  ) {
    transitioning = false
    guard player != nil else {
      controller.stopPictureInPicture()
      return
    }
    active = true
  }

  func pictureInPictureControllerDidStopPictureInPicture(_ controller: AVPictureInPictureController)
  {
    transitioning = false
    active = false
  }

  func pictureInPictureController(
    _ controller: AVPictureInPictureController,
    failedToStartPictureInPictureWithError error: any Error
  ) {
    transitioning = false
    active = false
    failure = "Could not start Picture in Picture for this video."
  }

  func pictureInPictureController(
    _ controller: AVPictureInPictureController, setPlaying playing: Bool
  ) {
    if playing { player?.play() } else { player?.pause() }
  }

  func pictureInPictureControllerTimeRangeForPlayback(_ controller: AVPictureInPictureController)
    -> CMTimeRange
  {
    guard let player, ![.idle, .loading, .failed].contains(player.state) else { return .invalid }
    guard let range = player.seekableRange, range.contains(player.currentTime) else {
      return .init(start: .zero, duration: .positiveInfinity)
    }
    return .init(
      start: CMTime(seconds: range.lowerBound, preferredTimescale: 600),
      end: CMTime(seconds: range.upperBound, preferredTimescale: 600))
  }

  func pictureInPictureControllerIsPlaybackPaused(_ controller: AVPictureInPictureController)
    -> Bool
  {
    player?.wantsPlayback != true
  }

  func pictureInPictureController(
    _ controller: AVPictureInPictureController, didTransitionToRenderSize size: CMVideoDimensions
  ) {}

  func pictureInPictureController(
    _ controller: AVPictureInPictureController, skipByInterval interval: CMTime
  ) async {
    try? await player?.skip(interval.seconds)
  }
}

#if os(iOS) || os(tvOS)
  /// Tie a host measurement to the route on which it was made. This
  /// listener never activates the session or takes over interruption policy.
  @MainActor final class RouteCalibration {
    let seconds: TimeInterval
    private var observers: [NSObjectProtocol] = []
    init(_ seconds: TimeInterval, player: XVPPlayer, observeReset: Bool) {
      self.seconds = seconds
      var names = [AVAudioSession.routeChangeNotification]
      if observeReset { names.append(AVAudioSession.mediaServicesWereResetNotification) }
      for name in names {
        observers.append(
          NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
            [weak self, weak player] _ in
            MainActor.assumeIsolated {
              if let self { player?.invalidateCalibration(self) }
            }
          })
      }
    }

    isolated deinit {
      for observer in observers { NotificationCenter.default.removeObserver(observer) }
    }
  }
#endif

/// Opt-in system interruption handling. The host owns audio routing and activation.
@MainActor final class AudioNotifications {
  private var observers: [NSObjectProtocol] = []

  #if os(macOS)
    /// Every player of a process hears what the center of the system says.
    static let system = NSWorkspace.shared.notificationCenter
  #else
    static let system = NotificationCenter.default
  #endif

  init(player: XVPPlayer, center: NotificationCenter = system) {
    #if os(macOS)
      for (name, sleeping) in [
        (NSWorkspace.willSleepNotification, true), (NSWorkspace.didWakeNotification, false),
      ] {
        observers.append(
          center.addObserver(forName: name, object: nil, queue: .main) { [weak player] _ in
            MainActor.assumeIsolated { player?.interruption(began: sleeping, resume: !sleeping) }
          })
      }
    #else
      observers.append(
        center.addObserver(
          forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main
        ) { [weak player] _ in
          MainActor.assumeIsolated { player?.resetSampleOutput() }
        })
      observers.append(
        center.addObserver(
          forName: AVAudioSession.interruptionNotification, object: nil, queue: .main
        ) { [weak player] note in
          guard let raw = note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt,
            let type = AVAudioSession.InterruptionType(rawValue: raw)
          else { return }
          let flags = AVAudioSession.InterruptionOptions(
            rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
          MainActor.assumeIsolated {
            player?.interruption(began: type == .began, resume: flags.contains(.shouldResume))
          }
        })
      observers.append(
        center.addObserver(
          forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main
        ) { [weak player] note in
          if note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
          {
            MainActor.assumeIsolated { player?.pause() }
          }
        })
    #endif
    self.center = center
  }
  private let center: NotificationCenter

  isolated deinit {
    for observer in observers { center.removeObserver(observer) }
  }
}
