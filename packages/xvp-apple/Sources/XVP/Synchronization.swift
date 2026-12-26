import AVFoundation
import XVPBridge

/// A host-authenticated observation of one finite timeline. Use a fresh
/// group ID for each media edition and each change of leader. Do not treat
/// the group ID as a credential. The host owns delivery and authorization.
public struct XVPSyncSample: Codable, Sendable {
  /// What leader and follower call the timeline that they share.
  public let group: UUID
  /// Counts up from 1. A follower ignores a sample that is not newer than its last one.
  public let sequence: UInt32
  /// Length in seconds.
  public let duration: Double
  /// Position in seconds.
  public let position: Double
  /// The speed, where 1 is normal.
  public let rate: Double
  /// Whether the leader plays. If not, the speed is the one that it plays with next.
  public let playing: Bool
}

/// A sampler belongs to the source present at creation, including replays.
@MainActor public final class XVPSyncLeader {
  private weak var player: XVPPlayer?
  private weak var source: Session?
  private let group: UUID
  private var sequence: UInt32 = 0

  fileprivate init(_ player: XVPPlayer, group: UUID, source: Session) {
    self.player = player
    self.group = group
    self.source = source
  }

  /// No observation during a seek, buffering or after replacement.
  public func sample() -> XVPSyncSample? {
    guard let player, let source, source === player.syncSource,
      let duration = player.duration, let position = player.syncPosition,
      player.state != .buffering, sequence < .max
    else { return nil }
    let playing = player.state == .playing
    let rate = Double(playing ? player.playbackRate : player.preferredRate)
    guard (0.5...2).contains(rate) else { return nil }
    sequence += 1
    return XVPSyncSample(
      group: group, sequence: sequence, duration: duration, position: position,
      rate: rate, playing: playing)
  }
}

/// One active leader per player. Retain the follower while receiving samples.
@MainActor public final class XVPSyncFollower {
  private weak var player: XVPPlayer?
  private let group: UUID
  private let start = ContinuousClock.now
  private var applying = false

  fileprivate init(_ player: XVPPlayer, group: UUID, source: Session) {
    self.player = player
    self.group = group
    xvp_apple_v1_follow(source.id)
  }

  /// Drift in seconds before correction. Positive means this player was behind.
  /// Returns nil for rejected or overlapping observations. Serialize calls.
  @discardableResult public func apply(_ sample: XVPSyncSample, age: TimeInterval) async throws
    -> TimeInterval?
  {
    try Task.checkCancellation()
    guard !applying, sample.group == group, let player, player.syncFollower === self,
      let source = player.syncSource, let duration = player.duration,
      let position = player.syncPosition
    else { return nil }
    let elapsed = start.duration(to: .now).components
    let seconds = Double(elapsed.seconds) + Double(elapsed.attoseconds) / 1e18
    let next = xvp_apple_v1_sync(
      source.id, sample.sequence, sample.duration, sample.position, sample.rate,
      sample.playing ? 1 : 0, age, duration, position, seconds)
    guard next.accepted != 0 else { return nil }
    applying = true
    defer { applying = false }
    try await player.correct(next, rate: Float(sample.rate), follower: self)
    return next.drift
  }

  /// Keep the last accepted playback settings. Discard subsequent messages.
  public func stop() {
    if player?.syncFollower === self { player?.syncFollower = nil }
  }
}

extension XVPPlayer {
  /// Make samples of this player, for others to follow.
  ///
  /// - Throws: ``XVPError/seekUnavailable`` without a finite item that can seek, and during a seek,
  ///   a loop or reverse playback.
  public func lead(group: UUID) throws -> XVPSyncLeader {
    guard let syncSource, syncPosition != nil else { throw XVPError.seekUnavailable }
    return XVPSyncLeader(self, group: group, source: syncSource)
  }

  /// Follow another player. This takes the place of an earlier follower.
  ///
  /// - Throws: ``XVPError/seekUnavailable`` without a finite item that can seek, and during a seek,
  ///   a loop or reverse playback.
  public func follow(group: UUID) throws -> XVPSyncFollower {
    guard let syncSource, syncPosition != nil else { throw XVPError.seekUnavailable }
    let follower = XVPSyncFollower(self, group: group, source: syncSource)
    syncFollower = follower
    return follower
  }

  fileprivate var syncPosition: Double? {
    guard let duration, duration > 0, duration.isFinite, connection != nil, seekableRange != nil,
      !isLive, !isReversing, loopRange == nil, requestedPosition == nil,
      state == .paused || state == .playing || state == .buffering || state == .ended
    else { return nil }
    if state == .ended { return duration }
    let position = software?.position ?? output.currentTime().seconds
    return position.isFinite ? min(duration, max(0, position)) : nil
  }
}

/// Transfer only the playback intent and position of an agreed finite
/// edition. Both apps must authenticate the channel and authorize the item.
/// Identifiers correlate messages. They are not credentials.
public struct XVPHandoffOffer: Codable, Sendable {
  /// The ``XVPArrival/request`` of the receiver.
  public let request: UUID
  /// What the receiver acknowledges.
  public let id: UUID
  /// Position, speed and length of the item, paused.
  public let timeline: XVPSyncSample
  /// Whether the receiver plays after the transfer.
  public let resume: Bool
}

@MainActor private final class HandoffOwner {
  weak var player: XVPPlayer?
  let follower: XVPSyncFollower
  let connection: UUID
  let deadline = ContinuousClock.now + .seconds(15)

  init(_ player: XVPPlayer, item: UUID) throws {
    guard let connection = player.connection else { throw XVPError.seekUnavailable }
    self.connection = connection
    self.player = player
    follower = try player.follow(group: item)
  }

  func current() throws -> XVPPlayer {
    guard let player, player.syncFollower === follower, player.connection == connection,
      player.state == .paused, !player.wantsPlayback, player.syncPosition != nil
    else { throw CancellationError() }
    guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
    return player
  }

  isolated deinit { follower.stop() }
}

/// Keep the source paused until the receiver confirms its seek. Explicitly
/// cancel a failed transaction if the sending app should resume playback.
@MainActor public final class XVPDeparture {
  /// Send this to the receiver.
  public let offer: XVPHandoffOffer
  private let owner: HandoffOwner

  fileprivate init(_ player: XVPPlayer, item: UUID, request: UUID) throws {
    guard player.syncFollower == nil, player.syncPosition != nil, let duration = player.duration,
      player.state == .paused || player.state == .playing
    else { throw XVPError.seekUnavailable }
    let resume = player.wantsPlayback
    player.pause()
    guard let position = player.syncPosition else { throw XVPError.seekUnavailable }
    owner = try HandoffOwner(player, item: item)
    let sample = XVPSyncSample(
      group: item, sequence: 1, duration: duration, position: position,
      rate: Double(player.preferredRate), playing: false)
    offer = XVPHandoffOffer(request: request, id: UUID(), timeline: sample, resume: resume)
  }

  /// Send the returned ID to the receiver only after this succeeds.
  public func commit(acknowledging id: UUID) throws -> UUID {
    guard id == offer.id else { throw XVPError.invalidSource }
    _ = try owner.current()
    owner.follower.stop()
    return offer.request
  }

  /// Leave a newer item, user action or already committed transfer alone.
  public func cancel() {
    defer { owner.follower.stop() }
    if offer.resume, let player = try? owner.current() { player.play() }
  }
}

/// One receiving reservation for a pre-opened, paused item.
@MainActor public final class XVPArrival {
  /// Send this to the other device, which needs it for its offer.
  public let request = UUID()
  private let owner: HandoffOwner
  private var used = false
  private var staged: Bool?

  fileprivate init(_ player: XVPPlayer, item: UUID) throws {
    guard player.syncFollower == nil, player.state == .paused, !player.wantsPlayback
    else { throw XVPError.seekUnavailable }
    owner = try HandoffOwner(player, item: item)
  }

  /// Seek without starting playback. Acknowledge only the returned offer ID.
  public func stage(_ offer: XVPHandoffOffer) async throws -> UUID {
    try Task.checkCancellation()
    guard !used, request == offer.request, !offer.timeline.playing, offer.timeline.sequence == 1
    else { throw XVPError.invalidSource }
    _ = try owner.current()
    used = true
    do {
      guard try await owner.follower.apply(offer.timeline, age: 0) != nil
      else { throw XVPError.invalidSource }
      _ = try owner.current()
      staged = offer.resume
      return offer.id
    } catch {
      cancel()
      throw error
    }
  }

  /// Apply the transported play or pause intent only on sender confirmation.
  public func activate(_ confirmation: UUID) throws {
    guard confirmation == request, let staged else { throw XVPError.invalidSource }
    let player = try owner.current()
    cancel()
    if staged { player.play() }
  }

  /// Give up the reservation. The player stays as it is.
  public func cancel() {
    used = true
    staged = nil
    owner.follower.stop()
  }
}

extension XVPPlayer {
  /// Reserve this paused player for one authenticated transfer within 15 seconds.
  public func prepareHandoff(item: UUID) throws -> XVPArrival {
    try XVPArrival(self, item: item)
  }

  /// Pause at the current clock and create an offer for a receiver request.
  public func beginHandoff(item: UUID, request: UUID) throws -> XVPDeparture {
    try XVPDeparture(self, item: item, request: request)
  }
}
