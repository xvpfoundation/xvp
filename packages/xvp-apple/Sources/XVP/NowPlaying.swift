import MediaPlayer

/// Opt in only when the app can give XVP exclusive use of the shared
/// command and information centers. Retain the token until playback ends.
/// AVKit manages its own native session.
@MainActor public final class XVPNowPlaying {
  enum Input: Sendable {
    case play, pause, toggle
    case position(Double)
    case skip(Double)
  }
  private static var owner: UUID?
  private let id = UUID()
  private weak var player: XVPPlayer?
  private let title: String
  private let artist: String?
  private let center = MPNowPlayingInfoCenter.default()
  private var registrations: [(MPRemoteCommand, Any, Bool)] = []
  private var receiver: Task<Void, Never>?
  private let channel = AsyncStream<Input>.makeStream(bufferingPolicy: .bufferingOldest(16))

  /// Returns nil for native playback, an unavailable item, another owner
  /// or an empty title. The app supplies display names and the audio session.
  public init?(_ player: XVPPlayer, title: String, artist: String? = nil) {
    let label = title.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !label.isEmpty, label.utf8.count <= 1024, (artist?.utf8.count ?? 0) <= 1024,
      Self.owner == nil, player.usesSoftwareDecoding,
      player.state == .paused || player.state == .playing || player.state == .buffering,
      center.nowPlayingInfo?.isEmpty != false
    else { return nil }
    self.title = label
    self.artist = artist
    self.player = player
    Self.owner = id
    player.nowPlaying = self
    let commands = MPRemoteCommandCenter.shared()
    bind(commands.playCommand) { _ in .play }
    bind(commands.pauseCommand) { _ in .pause }
    bind(commands.togglePlayPauseCommand) { _ in .toggle }
    if let range = player.seekableRange, !player.isLive {
      bind(commands.changePlaybackPositionCommand) { event in
        guard let event = event as? MPChangePlaybackPositionCommandEvent,
          range.contains(event.positionTime)
        else { return nil }
        return .position(event.positionTime)
      }
      for (command, sign) in [
        (commands.skipForwardCommand, 1.0), (commands.skipBackwardCommand, -1.0),
      ] {
        bind(command) { event in
          guard let event = event as? MPSkipIntervalCommandEvent,
            event.interval.isFinite, event.interval > 0
          else { return nil }
          return .skip(sign * event.interval)
        }
      }
    }
    receiver = Task { [weak self, stream = channel.stream] in
      for await input in stream {
        guard !Task.isCancelled, let self, Self.owner == self.id, let player = self.player else {
          break
        }
        switch input {
        case .play: player.play()
        case .pause: player.pause()
        case .toggle: player.wantsPlayback ? player.pause() : player.play()
        case .position(let seconds): try? await player.seek(to: seconds)
        case .skip(let seconds): try? await player.skip(seconds)
        }
      }
    }
    publish()
  }

  private func bind(
    _ command: MPRemoteCommand,
    _ parse: @escaping @Sendable (MPRemoteCommandEvent) -> Input?
  ) {
    let enabled = command.isEnabled
    let receive = handler
    let token = command.addTarget { @Sendable event in
      guard let input = parse(event) else { return .commandFailed }
      return receive(input)
    }
    registrations.append((command, token, enabled))
    command.isEnabled = true
  }

  // Commands can arrive off the main thread. A successful response means
  // queued for the current player. Removal closes even retained callbacks.
  var handler: @Sendable (Input) -> MPRemoteCommandHandlerStatus {
    { [sink = channel.continuation] input in
      switch sink.yield(input) {
      case .enqueued: return .success
      case .terminated: return .noActionableNowPlayingItem
      default: return .commandFailed
      }
    }
  }

  func publish() {
    guard Self.owner == id, let player else { return }
    var info: [String: Any] = [
      MPMediaItemPropertyTitle: title,
      MPNowPlayingInfoPropertyIsLiveStream: player.isLive,
      MPNowPlayingInfoPropertyPlaybackRate: player.state == .playing
        ? Double(player.preferredRate) : 0.0,
      MPNowPlayingInfoPropertyDefaultPlaybackRate: Double(player.preferredRate),
    ]
    if let artist { info[MPMediaItemPropertyArtist] = artist }
    if let duration = player.duration, !player.isLive {
      info[MPMediaItemPropertyPlaybackDuration] = duration
      info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = min(
        duration,
        max(0, player.software?.position ?? player.currentTime))
    }
    center.nowPlayingInfo = info
    #if os(macOS)
      switch player.state {
      case .playing: center.playbackState = .playing
      case .idle, .ended, .failed: center.playbackState = .stopped
      default: center.playbackState = .paused
      }
    #endif
  }

  /// Remove only handlers installed by this token. Playback can continue.
  public func stop() {
    guard Self.owner == id else { return }
    Self.owner = nil
    channel.continuation.finish()
    receiver?.cancel()
    receiver = nil
    for (command, token, enabled) in registrations {
      command.removeTarget(token)
      command.isEnabled = enabled
    }
    registrations.removeAll()
    #if os(macOS)
      center.playbackState = .stopped
    #endif
    center.nowPlayingInfo = nil
    player?.nowPlaying = nil
    player = nil
  }

  isolated deinit { stop() }
}
