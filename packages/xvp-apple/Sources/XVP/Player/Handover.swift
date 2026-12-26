import Foundation

/// What the reader does with sound.
struct SoundChange: Equatable {
  /// Nil for one that is flat.
  var equalizer: XVPEqualizer?
  var delay: TimeInterval

  init(equalizer: XVPEqualizer?, delay: TimeInterval) {
    self.equalizer = equalizer == .flat ? nil : equalizer
    self.delay = delay
  }
}

/// Gets another route ready to go on for the one of a player: the reader to change the sound,
/// or AVPlayer for a television.
///
/// The first route plays until the other one is where it is and plays as well, without a
/// sound. So nobody has to wait, and a source that only the first one can play is not
/// disturbed. This speaks of the reader for both.
@MainActor final class Handover {
  /// The number that the route of the reader has in the player.
  let number: UUID
  let route: ClassicRoute
  private weak var player: Player?
  private let isReady = Gate()
  private var failure: PlaybackError?
  private var work: Task<Void, Never>?
  /// Where the reader was sent last.
  private(set) var target: TimeInterval
  /// AVPlayer counts a live stream in a way of its own, and stays at its live edge.
  let keepsPlace: Bool

  /// The reader opens the source at `start`, paused.
  init(_ route: ClassicRoute, number: UUID, start: TimeInterval, for player: Player) {
    self.route = route
    self.number = number
    self.player = player
    target = start
    keepsPlace = route.kind == .reader || !player.isLive
    work = Task {
      do {
        try await prepare()
        self.player?.finish(self)
      } catch {
        if !Task.isCancelled { self.player?.giveUp(self) }
      }
    }
  }

  func cancel() { work?.cancel() }

  /// What the reader says until it takes over.
  func receive(_ change: RouteChange) {
    switch change {
    case .declined(let error), .status(.failed(let error)):
      failure = error
      isReady.open(.failure(error))
    case .status: isReady.open()
    case .preview, .interstitial, .metadata, .ending, .tookOver, .dropped: break
    }
  }

  private func prepare() async throws {
    try await isReady.wait()
    if route.kind == .system {
      // Only a film that plays goes to a television.
      try await route.follow(isPlaying: true)
      try await route.awaitTelevision()
    } else if !route.changesSound {
      throw PlaybackError(.unsupported, "The reader does not play this source by itself.")
    }
    var lead: TimeInterval = 0
    var choices = 0
    // A viewer can change something while this is on its way, so look again after each step.
    for round in 1... {
      while player?.isMoving == true { try await Task.sleep(for: .milliseconds(20)) }
      try check()
      let seeks = player?.seekNumber
      if let choice = try missingChoice() {
        choices += 1
        guard choices < 8 else { throw Self.missing }
        try await route.take(choice.track, of: choice.kind)
        continue
      }
      if let sound = player?.sound { await route.settle(sound) }
      guard let isPlaying = player?.isPlaying else { return }
      try await route.follow(isPlaying: isPlaying)
      try check()
      guard let player, try !isThere(player) else { return }
      guard keepsPlace else {
        try await Task.sleep(for: .milliseconds(20))
        continue
      }
      // While it plays, the other route goes on during the seek, for about as long as the last
      // one took.
      target = player.currentTime + (isPlaying ? lead : 0)
      let (rate, start) = (player.rate, ContinuousClock.now)
      try await route.seek(to: target)
      try await route.follow(isPlaying: isPlaying)
      try check()
      if isPlaying { lead = (ContinuousClock.now - start) / .seconds(1) * rate }
      guard round >= 8, !player.isMoving, try missingChoice() == nil else { continue }
      // The player corrects a small distance after this. A larger one means that the reader
      // counts in another way, as in some live streams, or that the viewer went on.
      if abs(route.position - player.currentTime) < 5 { return }
      if seeks == player.seekNumber {
        throw PlaybackError(.unsupported, "The reader does not find the position.")
      }
    }
  }

  /// Whether the reader does what the player does, so that nobody notices the change.
  private func isThere(_ player: Player) throws -> Bool {
    guard !player.isMoving, try missingChoice() == nil else { return false }
    let isPlaying = player.isPlaying
    guard route.status == .ended || route.status == (isPlaying ? .playing : .paused) else {
      return false
    }
    guard keepsPlace else { return true }
    let place = player.currentTime
    let distance = abs(route.position - place)
    return isPlaying ? distance < 0.1 : abs(place - target) < 0.001 && distance < 1
  }

  private func check() throws {
    try Task.checkCancellation()
    if let failure { throw failure }
  }

  private typealias Choice = (kind: MediaTrack.Kind, track: MediaTrack.ID?)
  private static let missing = PlaybackError(
    .unsupported, "The reader does not find the same tracks.")

  /// What the reader has to choose to play the same sound and subtitles, one after the
  /// other. Nil once it does.
  private func missingChoice() throws -> Choice? {
    guard let player else { return nil }
    let sounds = route.tracks.filter { $0.kind == .audio }
    // AVPlayer lists nothing where there is nothing to choose from.
    if let sound = player.selectedAudioTrack, route.kind == .reader || !sounds.isEmpty {
      let playing = sounds.first { $0.id == route.playing[.audio] }
      let same = sounds.counterpart(of: sound, among: player.audioTracks)
      if let same, same != playing { return (.audio, same.id) }
      guard same != nil || !sound.describesVideo && playing?.mayBe(sound) == true else {
        throw Self.missing
      }
    }
    let subtitles = route.tracks.filter { $0.kind == .subtitles }
    let shown = player.selectedSubtitleTrack.flatMap { $0.id.isExternal ? nil : $0 }
    let same = shown.flatMap {
      subtitles.counterpart(of: $0, among: player.subtitleTracks.filter { !$0.id.isExternal })
    }
    if shown != nil, same == nil { throw Self.missing }
    return same?.id == route.chosen[.subtitles] ? nil : (.subtitles, same?.id)
  }
}

extension MediaTrack {
  /// Whether nothing speaks against this being a track of another route.
  fileprivate func mayBe(_ other: MediaTrack) -> Bool {
    language.isEmpty || other.language.isEmpty || language == other.language
  }
}

extension [MediaTrack] {
  /// The one that is the same as a track of another route.
  ///
  /// Each route numbers and names tracks in its own way. The order tells which is which if
  /// both found as many. Otherwise it is the first with the same language. Nothing stands in
  /// for a sound that describes the picture.
  func counterpart(of track: MediaTrack, among others: [MediaTrack]) -> MediaTrack? {
    if count == others.count, let place = others.firstIndex(of: track), self[place].mayBe(track) {
      return self[place]
    }
    guard !track.language.isEmpty else { return nil }
    let same = filter { $0.language == track.language }
    return same.first { $0.describesVideo == track.describesVideo && $0.isForced == track.isForced }
      ?? (track.describesVideo ? nil : same.first)
  }
}
