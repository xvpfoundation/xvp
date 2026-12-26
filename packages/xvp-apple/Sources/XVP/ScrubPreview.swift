import AVFoundation
import XVPBridge

/// App-supplied preview images for a finite presentation. Images are
/// borrowed from the host's catalogue and never resolved from URLs.
public struct XVPPreviewTrack: Sendable {
  /// An image, and the positions that it stands for.
  public struct Frame: Sendable {
    /// Seconds from the start of the presentation.
    public let range: Range<TimeInterval>
    /// Up to 512 pixels on each side.
    public let image: CGImage

    public init(_ range: Range<TimeInterval>, image: CGImage) {
      self.range = range
      self.image = image
    }
  }

  private let frames: [Frame]
  let end: TimeInterval

  /// Up to 128 ordered, non-overlapping frames, 512 pixels per side,
  /// with a combined estimate of at most 32 MiB at the supplied row strides.
  public init(_ frames: [Frame]) throws {
    guard !frames.isEmpty, frames.count <= 128 else { throw XVPError.invalidSource }
    var remaining = 32 * 1024 * 1024
    var last = 0.0
    for frame in frames {
      let image = frame.image
      guard frame.range.lowerBound >= last, !frame.range.isEmpty, frame.range.upperBound.isFinite,
        (1...512).contains(image.width), (1...512).contains(image.height),
        image.bytesPerRow > 0, image.bytesPerRow <= remaining / image.height
      else { throw XVPError.invalidSource }
      remaining -= image.bytesPerRow * image.height
      last = frame.range.upperBound
    }
    self.frames = frames
    end = last
  }

  /// Frame intervals are half-open. Gaps intentionally have no preview.
  public func image(at seconds: TimeInterval) -> CGImage? {
    frames.first { $0.range.contains(seconds) }?.image
  }
}

extension XVPPlayer {
  /// Install app-provided images for this item. A new source clears them.
  /// Passing nil restores automatic local file previews.
  public func setPreviewTrack(_ track: XVPPreviewTrack?) throws {
    if let track {
      guard !isLive, let duration, track.end <= duration, seekableRange != nil
      else { throw XVPError.seekUnavailable }
    }
    cancelPreview()
    previewTrack = track
    previewRevision = UUID()
  }

  /// Get a picture without moving the playhead. Only the latest request
  /// may publish. Missing tracks, unsupported sources and gaps return nil.
  public func scrubPreview(at seconds: TimeInterval) async throws -> CGImage? {
    try Task.checkCancellation()
    guard seconds.isFinite, seconds >= 0, let connection, let duration, seconds < duration,
      !isLive, seekableRange?.contains(seconds) == true
    else { throw XVPError.seekUnavailable }
    cancelPreview()
    if let previewTrack { return previewTrack.image(at: seconds) }
    return try await localRead(connection, at: seconds, options: options) { worker in
      try await XVPMedia.thumbnail(worker: worker, maximumSize: 240)
    }
  }

  /// Scan up to 30 seconds from a paused position on a local file.
  /// Seek to 80 ms before the next sound only after uninterrupted quiet.
  /// The threshold is a peak level in dBFS, measured before gain and EQ.
  @discardableResult public func skipSilence(
    thresholdDB: Double = -50, minimum: TimeInterval = 0.5
  ) async throws -> TimeInterval? {
    try Task.checkCancellation()
    guard (-90 ... -30).contains(thresholdDB), (0.25...10).contains(minimum),
      let connection, let duration, !isLive, !isReversing, syncFollower == nil,
      state == .paused, !wantsPlayback, requestedPosition == nil, loopRange == nil,
      seekableRange != nil, snapshotFile != nil, options.audioDelay == 0,
      options.audioMix == nil
    else { throw XVPError.seekUnavailable }
    let position = software?.position ?? output.currentTime().seconds
    guard position >= 0, position + minimum < duration else { return nil }
    cancelPreview()
    var scan = XVPOptions()
    scan.silentLead = [thresholdDB, minimum]
    let request = previewRequest
    scanningSilence = true
    defer { if previewRequest == request { scanningSilence = false } }
    let target: Double? = try await localRead(connection, at: position, options: scan) { worker in
      let deadline = ContinuousClock.now + .seconds(10)
      while ContinuousClock.now < deadline {
        try Task.checkCancellation()
        guard request == self.previewRequest else { throw CancellationError() }
        let event = xvp_apple_v1_poll(worker)
        if let link = event.link { xvp_apple_v1_free_link(link) }
        if let sample = event.sample { Unmanaged<CMSampleBuffer>.fromOpaque(sample).release() }
        switch event.kind {
        case .pending: try await Task.sleep(for: .milliseconds(8))
        case .silence: return event.timestamp >= 0 ? event.timestamp : nil
        case .error: throw XVPError.playbackFailed(code: Int(event.code))
        default: throw XVPError.invalidSource
        }
      }
      throw XVPError.timedOut
    }
    guard let target else { return nil }
    guard request == previewRequest, connection == self.connection, state == .paused,
      syncFollower == nil, !wantsPlayback, requestedPosition == nil,
      abs((software?.position ?? output.currentTime().seconds) - position) < 0.001
    else { throw CancellationError() }
    guard target > position, target < duration else { return nil }
    scanningSilence = false
    try await seek(to: target)
    return currentTime
  }

  // Scrubbing and silence detection share one bounded local reader slot.
  private func localRead<Value>(
    _ connection: UUID, at seconds: Double, options: XVPOptions,
    read: @MainActor (UInt64) async throws -> Value?
  ) async throws -> Value? {
    guard let file = snapshotFile, options.headers.isEmpty, file.host?.isEmpty != false
    else { return nil }

    let request = previewRequest
    func check() throws {
      try Task.checkCancellation()
      guard request == previewRequest, connection == self.connection else {
        throw CancellationError()
      }
    }

    if let item = output.currentItem {
      guard let asset = item.asset as? AVURLAsset, asset.url == file else { return nil }
      let protected = try? await asset.load(.hasProtectedContent)
      try check()
      guard protected == false else { return nil }
    }
    // Never allocate a second local decoder while the previous one is
    // retiring. A slow or blocked reader leaves the timestamp usable.
    let deadline = ContinuousClock.now + .milliseconds(300)
    while previewWorker != 0 && xvp_apple_v1_finished(previewWorker) == 0 {
      guard ContinuousClock.now < deadline else { return nil }
      try await Task.sleep(for: .milliseconds(8))
      try check()
    }
    let worker = file.absoluteString.withCString { address in
      options.json.withCString { xvp_apple_v1_start(address, seconds, $0) }
    }
    guard worker != 0 else { throw XVPError.invalidSource }
    previewWorker = worker
    defer { xvp_apple_v1_stop(worker) }
    do {
      let result = try await read(worker)
      try check()
      return result
    } catch {
      try check()
      throw error
    }
  }

  func cancelPreview() {
    scanningSilence = false
    previewRequest = UUID()
    if previewWorker != 0 { xvp_apple_v1_stop(previewWorker) }
  }
}
