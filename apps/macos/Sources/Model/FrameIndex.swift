import AVFoundation

/// Sample cursors count pictures in presentation order, including a film with a changing rate.
actor FrameIndex {
  private let asset: AVURLAsset
  private let track: AVAssetTrack
  private let mapping: CMTimeMapping

  // Walking to the first sample on every clock tick gets slower as the movie plays.
  // Keep one timestamp per block and only walk within the block under the playhead.
  private static let block = 128
  private let starts: [CMTime]
  nonisolated let count: Int

  @concurrent init?(_ url: URL) async throws {
    guard url.isFileURL else { return nil }
    let asset = AVURLAsset(url: url)
    let tracks = try await asset.loadTracks(withMediaType: .video)
    guard tracks.count == 1, let track = tracks.first else { return nil }
    let edits = try await track.load(.segments).filter { !$0.isEmpty }
    try Task.checkCancellation()
    // A cut or repeated part has no single offset into the track.
    guard edits.count == 1, let mapping = edits.first?.timeMapping,
      mapping.source.duration > .zero, mapping.target.duration > .zero,
      mapping.source.end.isNumeric, mapping.target.end.isNumeric,
      let cursor = track.makeSampleCursor(presentationTimeStamp: mapping.source.start)
    else { return nil }

    var starts: [CMTime] = []
    var last = 0
    while cursor.presentationTimeStamp < mapping.source.end {
      try Task.checkCancellation()
      starts.append(cursor.presentationTimeStamp)
      let moved = cursor.stepInPresentationOrder(byCount: Int64(Self.block))
      last += Int(moved)
      if moved < Self.block { break }
    }
    guard !starts.isEmpty else { return nil }
    // A final step can land beyond the visible part of a trimmed track.
    while cursor.presentationTimeStamp >= mapping.source.end {
      guard cursor.stepInPresentationOrder(byCount: -1) == -1 else { return nil }
      last -= 1
    }
    self.asset = asset
    self.track = track
    self.mapping = mapping
    self.starts = starts
    count = last + 1
  }

  func number(at time: TimeInterval) -> Int? {
    guard !Task.isCancelled, time.isFinite else { return nil }
    if time <= mapping.target.start.seconds { return 0 }
    if time >= mapping.target.end.seconds { return count - 1 }
    let position = CMTime(seconds: time, preferredTimescale: 1_000_000_000)
    let source = CMTimeMapTimeFromRangeToRange(
      position, fromRange: mapping.target, toRange: mapping.source)
    // The player can round a sample timestamp to the preceding microsecond.
    let target = source + CMTime(value: 1, timescale: 1_000_000)
    var lower = 0
    var upper = starts.count
    while lower + 1 < upper {
      let middle = (lower + upper) / 2
      if starts[middle] <= target { lower = middle } else { upper = middle }
    }
    guard let cursor = track.makeSampleCursor(presentationTimeStamp: starts[lower]) else {
      return nil
    }
    var number = lower * Self.block
    let end = min(number + Self.block, count)
    while number + 1 < end, cursor.stepInPresentationOrder(byCount: 1) == 1,
      cursor.presentationTimeStamp <= target
    {
      number += 1
    }
    return number
  }
}
