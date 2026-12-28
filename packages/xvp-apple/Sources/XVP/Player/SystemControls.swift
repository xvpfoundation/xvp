import CoreGraphics
import MediaPlayer

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

/// What the lock screen, the Control Center and a remote control show of a player.
public struct NowPlaying: Sendable, Equatable {
  /// The name of the film, the episode or the song.
  public var title: String
  /// Who made it. Nil shows nothing.
  public var artist: String?
  /// The album or the series that it belongs to. Nil shows nothing.
  public var album: String?
  /// A cover. Nil shows none.
  public var artwork: CGImage?

  public init(
    title: String, artist: String? = nil, album: String? = nil, artwork: CGImage? = nil
  ) {
    self.title = title
    self.artist = artist
    self.album = album
    self.artwork = artwork
  }
}

/// Puts one player on the system's controls. There is one such place on a device. The last
/// player has it that asked for it or began to play.
@MainActor final class SystemControls {
  private static weak var owner: SystemControls?

  private weak var player: Player?
  private var targets: [(command: MPRemoteCommand, target: Any)] = []
  private var artwork: (image: CGImage, item: MPMediaItemArtwork)?
  var skipsToNext: (@MainActor () -> Void)?
  var skipsToPrevious: (@MainActor () -> Void)?
  /// Whether there is something before and after this. The system dims its buttons otherwise.
  var neighbors: (@MainActor () -> (previous: Bool, next: Bool))?

  init(player: Player) { self.player = player }

  var isOwner: Bool { Self.owner === self }

  /// Show this now, if this player has the controls or takes them.
  func publish(_ item: NowPlaying, takes: Bool) {
    guard let player, player.status != .idle else { return release() }
    guard takes || isOwner else { return }
    take()
    // During a break the system shows how far the ad is.
    let ad = player.interstitial
    let rate = ad == nil ? player.rate : 1
    var info: [String: Any] = [
      MPMediaItemPropertyTitle: item.title,
      MPNowPlayingInfoPropertyIsLiveStream: player.isLive,
      MPNowPlayingInfoPropertyDefaultPlaybackRate: player.rate,
      MPNowPlayingInfoPropertyPlaybackRate: player.status == .playing ? rate : 0,
      MPNowPlayingInfoPropertyElapsedPlaybackTime: ad?.clock.time ?? player.currentTime,
    ]
    let isMusic = player.pictureSize == nil && player.videoTracks.isEmpty
    let kind: MPNowPlayingInfoMediaType = isMusic ? .audio : .video
    info[MPNowPlayingInfoPropertyMediaType] = kind.rawValue
    info[MPMediaItemPropertyArtist] = item.artist
    info[MPMediaItemPropertyAlbumTitle] = item.album
    info[MPMediaItemPropertyPlaybackDuration] = ad == nil ? player.duration : ad?.duration
    if let image = item.artwork { info[MPMediaItemPropertyArtwork] = cover(image) }
    let center = MPNowPlayingInfoCenter.default()
    center.nowPlayingInfo = info
    #if os(macOS)
      center.playbackState = player.isPlaying ? .playing : .paused
    #endif
  }

  private func cover(_ image: CGImage) -> MPMediaItemArtwork {
    if let artwork, artwork.image === image { return artwork.item }
    let size = CGSize(width: image.width, height: image.height)
    // The system asks for the image on a queue of its own.
    let item = MPMediaItemArtwork(boundsSize: size) { @Sendable _ in
      #if os(macOS)
        NSImage(cgImage: image, size: size)
      #else
        UIImage(cgImage: image)
      #endif
    }
    artwork = (image, item)
    return item
  }

  private func take() {
    let center = MPRemoteCommandCenter.shared()
    if Self.owner !== self {
      Self.owner?.release()
      Self.owner = self
      on(center.playCommand) { player, _ in player.play() }
      on(center.pauseCommand) { player, _ in player.pause() }
      on(center.togglePlayPauseCommand) { player, _ in player.togglePlayback() }
      on(center.skipForwardCommand) { player, value in
        player.skip(by: value ?? player.skipInterval)
      }
      on(center.skipBackwardCommand) { player, value in
        player.skip(by: -(value ?? player.skipInterval))
      }
      on(center.changePlaybackPositionCommand) { player, value in
        if let value { player.seek(to: value) }
      }
      on(center.changePlaybackRateCommand) { player, value in
        if let value { player.rate = value }
      }
      center.changePlaybackRateCommand.supportedPlaybackRates = [
        0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3,
      ]
      if skipsToNext != nil {
        on(center.nextTrackCommand) { [weak self] _, _ in self?.skipsToNext?() }
      }
      if skipsToPrevious != nil {
        on(center.previousTrackCommand) { [weak self] _, _ in self?.skipsToPrevious?() }
      }
    }
    if let player {
      let intervals = [NSNumber(value: player.skipInterval)]
      center.skipForwardCommand.preferredIntervals = intervals
      center.skipBackwardCommand.preferredIntervals = intervals
    }
    // A stream without a way back has no positions to go to.
    let canSeek = player?.timeline != nil && player?.interstitial == nil
    center.changePlaybackPositionCommand.isEnabled = canSeek
    center.skipForwardCommand.isEnabled = canSeek
    center.skipBackwardCommand.isEnabled = canSeek
    updateNeighbors()
  }

  /// The queue changed around the item that plays.
  func updateNeighbors() {
    guard isOwner, let neighbors = neighbors?() else { return }
    let center = MPRemoteCommandCenter.shared()
    center.nextTrackCommand.isEnabled = neighbors.next
    center.previousTrackCommand.isEnabled = neighbors.previous
  }

  private func on(
    _ command: MPRemoteCommand, _ action: @escaping @MainActor (Player, Double?) -> Void
  ) {
    command.isEnabled = true
    let target = command.addTarget { @Sendable [weak self] event in
      let value: Double? =
        switch event {
        case let event as MPSkipIntervalCommandEvent: event.interval
        case let event as MPChangePlaybackPositionCommandEvent: event.positionTime
        case let event as MPChangePlaybackRateCommandEvent: Double(event.playbackRate)
        default: nil
        }
      // The system does not promise a thread.
      Task { @MainActor in
        if let player = self?.player { action(player, value) }
      }
      return .success
    }
    targets.append((command, target))
  }

  func release() {
    guard Self.owner === self else { return }
    Self.owner = nil
    for (command, target) in targets {
      command.removeTarget(target)
      command.isEnabled = false
    }
    targets = []
    let center = MPNowPlayingInfoCenter.default()
    center.nowPlayingInfo = nil
    #if os(macOS)
      center.playbackState = .stopped
    #endif
  }

  isolated deinit { release() }
}
