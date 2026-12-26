import Foundation
import Observation

/// An item in a break of a stream, such as an ad.
///
/// HLS playlists announce breaks as date ranges of the class `com.apple.hls.interstitial`.
public struct Interstitial: Sendable {
  /// The name of the break in the playlist.
  public let id: String
  /// Which item of the break this is, from zero.
  public let index: Int
  /// How many items the break has.
  public let count: Int
  /// Whether ``Player/skipInterstitial()`` works now. A stream can forbid it, or allow it
  /// after some seconds.
  public let isSkippable: Bool
  /// Whether the service wants a button for that now.
  public let offersSkip: Bool
  /// Length of the item in seconds. Nil until it is known.
  public let duration: TimeInterval?
  /// How far the item is, several times a second.
  public let clock: PlaybackClock
}

extension Interstitial: Equatable {
  /// Whether both describe the same item in the same state. How far it is does not count.
  public static func == (left: Self, right: Self) -> Bool {
    left.id == right.id && left.index == right.index && left.count == right.count
      && left.isSkippable == right.isSkippable && left.offersSkip == right.offersSkip
      && left.duration == right.duration && left.clock === right.clock
  }
}

/// Shows the breaks of a stream in a player of its own.
///
/// Rust decides what plays and when. This carries it out and says how it goes.
@MainActor @Observable final class SecondPlayer {
  @ObservationIgnored private(set) lazy var player = Player(for: self)
  @ObservationIgnored var answer: (UInt32, SecondEvent) -> Void = { _, _ in }
  private var ad: SecondOrder.Ad?
  /// A view shows it over the stream, also for a moment after the break.
  private var isVisible = false
  @ObservationIgnored private let source: MediaSource
  @ObservationIgnored private let options: PlaybackOptions
  /// Opens an ad, and then says how far it is.
  @ObservationIgnored private var work: Task<Void, Never>?
  @ObservationIgnored private var volume: (level: Float, isMuted: Bool) = (1, false)
  @ObservationIgnored private var surfaceSize: (width: UInt32, height: UInt32) = (0, 0)

  init(_ source: MediaSource, _ options: PlaybackOptions, session: String) {
    self.source = source
    var own = PlaybackOptions()
    own.playsInterstitials = false
    own.maximumBitrate = options.maximumBitrate
    own.audioLanguage = options.audioLanguage
    own.prefersAudioDescription = options.prefersAudioDescription
    own.subtitleLanguages = options.subtitleLanguages
    own.clientData = options.clientData.map {
      ClientData(sessionID: session, usesHeaders: $0.usesHeaders)
    }
    self.options = own
  }

  var visible: Player? { isVisible ? player : nil }

  var interstitial: Interstitial? {
    ad.map {
      Interstitial(
        id: $0.id, index: $0.index, count: $0.count, isSkippable: $0.skippable,
        offersSkip: $0.offered, duration: player.duration, clock: player.clock)
    }
  }

  /// What the controls show during a break.
  func status(isPlaying: Bool) -> PlaybackStatus? {
    guard ad != nil else { return nil }
    return switch player.status {
    case .playing, .paused, .buffering, .reconnecting: player.status
    // One ad is over, and the next one is on its way.
    case .idle, .loading, .ended, .failed: isPlaying ? .buffering : .paused
    }
  }

  func obey(_ order: SecondOrder) {
    switch order {
    case .open(let number, let address): open(address, number)
    case .show(let ad):
      self.ad = ad
      if ad == nil { player.pause() } else { isVisible = true }
    case .play(let plays): plays ? player.play() : player.pause()
    case .close: close()
    }
  }

  private func open(_ address: String, _ number: UInt32) {
    work?.cancel()
    guard let url = URL(string: address) else {
      answer(number, .failed)
      return
    }
    // What signs in to the server of the stream is for no other server.
    let isAtHome = source.url.flatMap(Origin.init) == Origin(url)
    var item = MediaSource(url, headers: isAtHome ? source.headers : [:])
    item.prepareRequest = source.prepareRequest
    player.volume = volume.level
    player.isMuted = volume.isMuted
    player.surfaceSize = surfaceSize
    let events = player.events
    work = Task { [weak self, player, options, item] in
      do {
        try await player.open(item, options: options)
      } catch {
        if !Task.isCancelled { self?.answer(number, .failed) }
        return
      }
      self?.answer(number, .ready)
      for await _ in events.withTicks(of: .milliseconds(100)) {
        guard let self, !Task.isCancelled else { return }
        if self.report(number) { return }
      }
    }
  }

  /// Say how far it is. True if nothing follows.
  private func report(_ number: UInt32) -> Bool {
    switch player.status {
    case .ended:
      let length = player.duration ?? player.currentTime
      answer(number, .ended(MediaTime(seconds: length) ?? .zero))
      return true
    case .failed:
      answer(number, .failed)
      return true
    case .playing:
      if let time = MediaTime(seconds: player.currentTime) { answer(number, .at(time)) }
      return false
    case .idle, .loading, .paused, .buffering, .reconnecting: return false
    }
  }

  func close() {
    work?.cancel()
    work = nil
    ad = nil
    isVisible = false
    player.close()
  }

  // MARK: What is the same for both players

  func setVolume(_ volume: Float, isMuted: Bool) {
    self.volume = (volume, isMuted)
    player.volume = volume
    player.isMuted = isMuted
  }

  func setSurfaceSize(_ size: (width: UInt32, height: UInt32)) {
    surfaceSize = size
    player.surfaceSize = size
  }

  func setHidden(_ isHidden: Bool) { player.isHidden = isHidden }
  func handle(_ event: SystemEvent) { player.handle(event) }
}

extension AsyncStream where Element: Sendable {
  /// Each element at once, and in between one more look at this interval.
  fileprivate func withTicks(of interval: Duration) -> AsyncStream<Void> {
    AsyncStream<Void> { continuation in
      let elements = Task {
        for await _ in self { continuation.yield() }
        continuation.finish()
      }
      let ticks = Task {
        while !Task.isCancelled {
          continuation.yield()
          try? await Task.sleep(for: interval)
        }
      }
      continuation.onTermination = { _ in
        elements.cancel()
        ticks.cancel()
      }
    }
  }
}
