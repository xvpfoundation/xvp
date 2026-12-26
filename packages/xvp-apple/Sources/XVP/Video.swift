import AVFoundation
import CoreImage

/// Adjust decoded pictures before compositing captions. Values are percentages.
/// Non-neutral settings use private software frames in the Rust reader.
public struct XVPPicture: Encodable, Sendable, Equatable {
  /// From -100 to 100. Zero changes nothing.
  public let brightness: Int
  /// From 0 to 200. 100 changes nothing.
  public let contrast: Int
  /// From 0, which is gray, to 200. 100 changes nothing.
  public let saturation: Int

  /// Brightness shifts luma by −100...100. Contrast and saturation scale
  /// from 0 to 200, with 100 preserving the original value.
  public init?(brightness: Int = 0, contrast: Int = 100, saturation: Int = 100) {
    guard (-100...100).contains(brightness), (0...200).contains(contrast),
      (0...200).contains(saturation)
    else { return nil }
    self.brightness = brightness
    self.contrast = contrast
    self.saturation = saturation
  }

  var isNeutral: Bool { brightness == 0 && contrast == 100 && saturation == 100 }
}

/// How the inline video occupies its view. PiP keeps the system aspect ratio.
public enum XVPVideoSizing: Sendable {
  /// Preserve the entire picture, adding bars where necessary.
  case fit
  /// Preserve proportions, cropping the edges to cover the view.
  case fill
  /// Match the view's dimensions even when the picture is distorted.
  case stretch
  /// Correct the display aspect of anamorphic or incorrectly tagged video.
  case fourByThree, sixteenByNine

  var forcedAspect: CGFloat? {
    switch self {
    case .fourByThree: 4 / 3
    case .sixteenByNine: 16 / 9
    default: nil
    }
  }

  var gravity: AVLayerVideoGravity {
    switch self {
    case .fit: .resizeAspect
    case .fill: .resizeAspectFill
    case .stretch, .fourByThree, .sixteenByNine: .resize
    }
  }
}

/// Output counters at the time of collection. Unavailable measurements are nil.
/// No media addresses or request headers are exposed.
public struct XVPStatistics: Sendable {
  /// What plays the media.
  public enum Output: Sendable {
    /// AVPlayer.
    case native
    /// The reader, with the sample buffer renderers of the system.
    case sampleBuffers
  }
  /// What plays the media.
  public let output: Output
  /// ``XVPPlayer/reconnectAttempts`` at that moment.
  public let reconnectAttempts: Int
  /// Total video frames reported by the sample renderer, including drops.
  public let videoFrames: Int?
  /// Pictures that were not shown in time.
  public let droppedFrames: Int?
  /// Damaged pictures. Nil for AVPlayer.
  public let corruptedFrames: Int?
  /// By how many seconds all pictures together came too late. Nil for AVPlayer.
  public let accumulatedFrameDelay: TimeInterval?
  /// Counts from the current native item's access log.
  public let stalls: Int?
  /// Bytes that AVPlayer loaded. Nil for the reader.
  public let bytesTransferred: Int64?
}

extension XVPPlayer {
  // The frame covering a pause between two timestamps is still the current
  // frame. Walk past it and any duplicate timestamps in presentation order.
  @concurrent static func previousPicture(in asset: AVAsset, at position: CMTime)
    async throws -> CMTime?
  {
    guard position.isNumeric,
      let track = try await asset.loadTracks(withMediaType: .video).first
    else { throw XVPError.seekUnavailable }
    let segments = try await track.load(.segments)
    guard !segments.isEmpty else { throw XVPError.seekUnavailable }
    let limit = position + CMTime(value: 1, timescale: 1_000_000)
    var current: CMTime?
    var budget = 4096
    for segment in segments.reversed() where !segment.isEmpty {
      try Task.checkCancellation()
      let map = segment.timeMapping
      guard map.target.start <= limit, map.source.duration > .zero else { continue }
      let mediaTime = CMTimeMapTimeFromRangeToRange(
        min(limit, map.target.end), fromRange: map.target, toRange: map.source)
      guard let cursor = track.makeSampleCursor(presentationTimeStamp: mediaTime)
      else { throw XVPError.seekUnavailable }
      while cursor.presentationTimeStamp >= map.source.start {
        try Task.checkCancellation()
        guard budget > 0 else { throw XVPError.seekUnavailable }
        budget -= 1
        let time = CMTimeMapTimeFromRangeToRange(
          cursor.presentationTimeStamp, fromRange: map.source, toRange: map.target)
        if time <= limit && map.target.containsTime(time) {
          if let current, time < current { return time }
          current = time
        }
        if cursor.stepInPresentationOrder(byCount: -1) != -1 { break }
      }
    }
    return nil
  }

  // AVPlayerItem.step can jump to a later sync sample. Resolve the actual
  // presentation successor off the main actor before issuing an exact seek.
  @concurrent static func nextPicture(in asset: AVAsset, after position: CMTime)
    async throws -> CMTime?
  {
    guard let track = try await asset.loadTracks(withMediaType: .video).first
    else { throw XVPError.seekUnavailable }
    // A sample cursor uses media time. MP4 edit lists can trim encoder
    // delay, leaving the first PTS well above zero on that clock.
    let segments = try await track.load(.segments)
    guard !segments.isEmpty else { throw XVPError.seekUnavailable }
    let limit = position + CMTime(value: 1, timescale: 1_000_000)
    for segment in segments where !segment.isEmpty {
      try Task.checkCancellation()
      let map = segment.timeMapping
      guard map.target.end > limit, map.source.duration > .zero else { continue }
      let origin = max(position, map.target.start)
      let mediaTime = CMTimeMapTimeFromRangeToRange(
        origin, fromRange: map.target, toRange: map.source)
      guard let cursor = track.makeSampleCursor(presentationTimeStamp: mediaTime)
      else { throw XVPError.seekUnavailable }
      while cursor.presentationTimeStamp < map.source.end {
        try Task.checkCancellation()
        let pts = cursor.presentationTimeStamp
        let time = CMTimeMapTimeFromRangeToRange(pts, fromRange: map.source, toRange: map.target)
        if time > limit && map.target.containsTime(time) { return time }
        if cursor.stepInPresentationOrder(byCount: 1) != 1 { break }
      }
    }
    return nil
  }

  /// Request a snapshot of system metrics without polling on each video frame.
  public func statistics() async -> XVPStatistics? {
    if let software {
      let worker = software.worker
      // EOF retires the decoder but leaves the final renderer attached.
      // Its counters are still useful until this connection is replaced.
      guard let connection, worker != 0 || state == .ended else { return nil }
      let metrics = await software.layer.sampleBufferRenderer.videoPerformanceMetrics
      guard self.connection == connection, self.software === software,
        worker == software.worker, !Task.isCancelled
      else {
        return nil
      }
      return XVPStatistics(
        output: .sampleBuffers, reconnectAttempts: reconnectAttempts,
        videoFrames: metrics?.totalNumberOfFrames, droppedFrames: metrics?.numberOfDroppedFrames,
        corruptedFrames: metrics?.numberOfCorruptedFrames,
        accumulatedFrameDelay: metrics?.totalAccumulatedFrameDelay, stalls: nil,
        bytesTransferred: nil)
    }
    guard let item = output.currentItem else { return nil }
    let log = item.accessLog()?.events ?? []
    return XVPStatistics(
      output: .native, reconnectAttempts: reconnectAttempts, videoFrames: nil,
      droppedFrames: log.total(\.numberOfDroppedVideoFrames),
      corruptedFrames: nil, accumulatedFrameDelay: nil,
      stalls: log.total(\.numberOfStalls), bytesTransferred: log.total(\.numberOfBytesTransferred))
  }

  /// Capture a paused picture at its original aspect ratio. Returns nil for
  /// unavailable or protected frames and when playback changes during capture.
  public func snapshot(maximumSize: Int = 1920) async -> CGImage? {
    guard managedAsset == nil, state == .paused, requestedPosition == nil,
      (1...4096).contains(maximumSize),
      !Task.isCancelled
    else { return nil }
    let position = currentTime
    let operation = snapshotOperation
    let image: CGImage?
    if let software {
      let worker = software.worker
      // A seek can land on audio before the captioned picture has arrived.
      // A separate thumbnail would omit captions and a flushed layer may
      // still show the previous picture. Wait only for this seek generation.
      if software.videoFrames == 0, !isLive, snapshotFile == nil,
        media?.tracks.contains(where: { $0.kind == .video && $0.selected }) == true
      {
        guard let connection else { return nil }
        do {
          try await waitForPicture(software, connection, operation)
        } catch { return nil }
        guard software.worker == worker, software.videoFrames > 0,
          state == .paused, currentTime == position, requestedPosition == nil
        else { return nil }
      }
      var picture = software.pausedPreview(at: position) ?? software.displayedPicture()
      #if os(macOS) || os(tvOS)
        if picture == nil, snapshotFile == nil {
          // A stepped or restored layer can lag its timebase. Wait for a
          // matching submission when no independent file decode is possible.
          let deadline = ContinuousClock.now + .milliseconds(150)
          while picture == nil && ContinuousClock.now < deadline {
            do { try await Task.sleep(for: .milliseconds(5)) } catch { return nil }
            guard self.software === software, software.worker == worker, state == .paused,
              snapshotOperation == operation, currentTime == position, requestedPosition == nil
            else { return nil }
            picture = software.pausedPreview(at: position) ?? software.displayedPicture()
          }
        }
      #endif
      if let buffer = picture {
        image = await ThumbnailContext.render(
          CIImage(cvPixelBuffer: buffer), maximumSize: maximumSize)
      } else if let snapshotFile {
        image = try? await XVPMedia.thumbnail(
          snapshotFile, at: software.position, maximumSize: maximumSize, options: options)
      } else {
        return nil
      }
      guard self.software === software, software.worker == worker else { return nil }
    } else {
      guard let item = output.currentItem, !isLive else { return nil }
      let generator = AVAssetImageGenerator(asset: item.asset)
      generator.appliesPreferredTrackTransform = true
      generator.maximumSize = CGSize(width: maximumSize, height: maximumSize)
      generator.requestedTimeToleranceBefore = .zero
      generator.requestedTimeToleranceAfter = .zero
      let requested = output.currentTime()
      #if os(macOS) || os(tvOS)
        var frame = try? await generator.image(at: requested)
        // For remote MP4 the generator can include the preceding sample's
        // end even with zero tolerance. Only replace it when the returned
        // timestamp proves a new picture starts exactly at this boundary.
        if let previous = frame?.actualTime, previous < requested,
          let url = (item.asset as? AVURLAsset)?.url, !url.isFileURL,
          ["mp4", "mov", "m4v"].contains(url.pathExtension.lowercased()),
          output.currentItem === item, snapshotOperation == operation, !Task.isCancelled
        {
          let tick = CMTime(value: 1, timescale: 1_000_000_000)
          let next = requested.convertScale(tick.timescale, method: .roundTowardZero) + tick
          if let candidate = try? await generator.image(at: next), candidate.actualTime == requested
          {
            frame = candidate
          }
        }
        image = frame?.image
      #else
        image = try? await generator.image(at: requested).image
      #endif
      guard output.currentItem === item else { return nil }
    }
    guard !Task.isCancelled, state == .paused, snapshotOperation == operation,
      currentTime == position, requestedPosition == nil
    else { return nil }
    return image
  }

}

extension Array where Element == AVPlayerItemAccessLogEvent {
  /// Negative values indicate unknown counts. Avoid reporting a partial total.
  fileprivate func total<T: FixedWidthInteger>(_ key: KeyPath<Element, T>) -> T? {
    guard !isEmpty else { return nil }
    var total: T = 0
    for event in self {
      let count = event[keyPath: key]
      let (next, overflow) = total.addingReportingOverflow(count)
      guard count >= 0, !overflow else { return nil }
      total = next
    }
    return total
  }
}
