import AVFoundation

/// Apple can report disjoint ranges. Keep real gaps while hiding sub-millisecond
/// rounding between consecutive PCM buffers on the renderer's timebase.
struct PresentationSpans {
  private(set) var spans: [Range<Double>] = []

  mutating func insert(_ start: Double, _ end: Double) {
    guard start.isFinite, end.isFinite, start < end else { return }
    // Almost every sample extends the last run. No allocation in that case.
    if let last = spans.last, start >= last.lowerBound, start <= last.upperBound + 0.001 {
      if end > last.upperBound { spans[spans.count - 1] = last.lowerBound..<end }
      return
    }
    let first = spans.firstIndex { $0.upperBound + 0.001 >= start } ?? spans.endIndex
    var upper = end
    var lower = start
    var index = first
    while index < spans.count, spans[index].lowerBound <= upper + 0.001 {
      lower = min(lower, spans[index].lowerBound)
      upper = max(upper, spans[index].upperBound)
      index += 1
    }
    spans.replaceSubrange(first..<index, with: [lower..<upper])
  }

  /// Bound state for a long-running or discontinuous sample stream.
  mutating func submit(_ start: Double, _ end: Double) {
    insert(start, end)
    if spans.count > 64 { spans.removeFirst(spans.count - 64) }
  }

  static func native(_ times: [NSValue]) -> [Range<Double>] {
    var result = Self()
    for value in times.prefix(256) {
      let range = value.timeRangeValue
      result.insert(range.start.seconds, range.end.seconds)
    }
    return result.spans
  }
}

/// Track actual enqueues. A pending sample, a demuxed packet and an advertised
/// DVR window provide no evidence that the renderer can play that interval.
struct SubmittedMedia {
  var video = PresentationSpans()
  var audio = PresentationSpans()
  var needsVideo = false
  var needsAudio = false

  /// Metadata can change at a DASH period boundary without a renderer flush.
  /// Never wait for more samples from a track the new period doesn't carry.
  mutating func select(video hasVideo: Bool, audio hasAudio: Bool) {
    needsVideo = hasVideo
    needsAudio = hasAudio
    if !hasVideo { video = PresentationSpans() }
    if !hasAudio { audio = PresentationSpans() }
  }

  func playable(from start: Double, until limit: Double) -> [Range<Double>] {
    guard start.isFinite, start < limit else { return [] }
    let videoRequired = needsVideo || !video.spans.isEmpty
    let audioRequired = needsAudio || !audio.spans.isEmpty
    guard videoRequired || audioRequired else { return [] }
    let images = videoRequired ? video.spans : audio.spans
    let samples = audioRequired ? audio.spans : video.spans
    var result: [Range<Double>] = []
    var i = 0
    var j = 0
    while i < images.count && j < samples.count {
      let picture = images[i]
      let sound = samples[j]
      let low = max(start, picture.lowerBound, sound.lowerBound)
      let high = min(limit, picture.upperBound, sound.upperBound)
      if low < high { result.append(low..<high) }
      if picture.upperBound <= sound.upperBound { i += 1 }
      if sound.upperBound <= picture.upperBound { j += 1 }
    }
    return result
  }
}
