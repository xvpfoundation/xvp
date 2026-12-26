import AVFoundation
import Testing

@testable import XVP

struct BufferingTests {
  #if DEBUG
    @MainActor @Test func aQuantizedMarkerStillAdvancesWithoutInventingMotion() {
      // Frame 12 of the 256x144 Microsoft MPEG-4 fixtures has a dark
      // centre block inside a white cell. A single-pixel read returns 0.
      let stamp = MatrixProbe.timecode(width: 256, height: 144) { x, y in
        guard (12..<24).contains(x) else { return 16 }
        return x < 16 ? 235 : (y < 8 ? 112 : 176)
      }
      #expect(stamp == 2)
      let h263 = MatrixProbe.timecode(width: 176, height: 144) { x, y in
        guard (8..<16).contains(x) else { return 16 }
        return y < 8 ? 75 : 132
      }
      #expect(h263 == 2)
      let speck = MatrixProbe.timecode(width: 256, height: 144) { x, y in
        x == 15 && y == 5 ? 235 : 16
      }
      #expect(speck == 0)
    }
  #endif

  #if os(iOS) || os(macOS)
    @MainActor @Test func pausedScrubberKeepsAnIntervalForTheLastPicture() {
      let dvr = 60.0...120.0
      #expect(PlaybackScrubber.destination(120, in: dvr, paused: true) == 119.95)
      #expect(PlaybackScrubber.destination(120, in: dvr, paused: false) == 120)
      #expect(PlaybackScrubber.destination(20, in: dvr, paused: true) == 60)
      #expect(PlaybackScrubber.destination(75, in: dvr, paused: true) == 75)
      let short = PlaybackScrubber.destination(1, in: 0...0.1, paused: true)
      #expect(abs(short - 0.09) < 0.0001)
    }
  #endif

  @Test func nativeRangesSortMergeAndIgnoreInvalidTimes() {
    func time(_ seconds: Double) -> CMTime { CMTime(seconds: seconds, preferredTimescale: 10000) }
    func span(_ start: Double, _ end: Double) -> NSValue {
      NSValue(timeRange: CMTimeRange(start: time(start), end: time(end)))
    }
    let ranges = [
      span(7, 9), span(2, 4), span(0, 1), span(5, 6), span(1.0001, 2),
      span(7, 7), NSValue(timeRange: .invalid),
    ]
    #expect(PresentationSpans.native(ranges) == [0..<4, 5..<6, 7..<9])
  }

  @Test func bothRenderersMustCoverEachUnconsumedInterval() {
    var queue = SubmittedMedia(needsVideo: true, needsAudio: true)
    queue.video.submit(0, 3)
    queue.video.submit(4, 5)
    #expect(queue.playable(from: 0, until: 10).isEmpty)
    queue.audio.submit(0, 1)
    queue.audio.submit(1.5, 7)
    #expect(queue.playable(from: 0.25, until: 4.5) == [0.25..<1, 1.5..<3, 4..<4.5])
    #expect(queue.playable(from: 5, until: 10).isEmpty)
  }

  @Test func aNewPeriodCanRemoveEitherTrackWithoutFlushingTheOther() {
    var queue = SubmittedMedia(needsVideo: true, needsAudio: true)
    queue.video.submit(0, 2)
    queue.audio.submit(0, 2)
    queue.select(video: true, audio: false)
    queue.video.submit(2, 4)
    #expect(queue.audio.spans.isEmpty)
    #expect(queue.playable(from: 2, until: 4) == [2..<4])
    queue.select(video: false, audio: true)
    queue.audio.submit(4, 6)
    #expect(queue.video.spans.isEmpty)
    #expect(queue.playable(from: 4, until: 6) == [4..<6])
  }

  @Test func audioOnlyAndVideoOnlyKeepBoundedDisjointRuns() {
    var queue = SubmittedMedia()
    queue.audio.submit(1, 4)
    #expect(queue.playable(from: 0, until: 3) == [1..<3])
    queue = SubmittedMedia()
    for i in 0..<300 {
      queue.video.submit(Double(i), Double(i) + 0.5)
    }
    #expect(queue.video.spans.count == 64)
    #expect(queue.playable(from: 298, until: 300) == [298..<298.5, 299..<299.5])
  }
}

extension CodecTests {
  @Test func playingBufferAndPlayheadShareTheSameClockReading() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, autoplay: true, decoding: .software)
    try await wait(player) {
      player.state == .playing && player.currentTime >= 0.3 && !player.bufferedRanges.isEmpty
    }
    let interval = try #require(player.bufferedRanges.first)
    #expect(interval.contains(player.currentTime))
  }

  @Test func submittedRangesFollowPausedSeekAndClose() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    #expect(player.bufferedRanges.isEmpty)
    try await player.open(clip, decoding: .software)
    try await wait(player) { !player.bufferedRanges.isEmpty }
    let initial = try #require(player.bufferedRanges.last)
    #expect(initial.upperBound < 1)
    try await player.seek(to: 2.5)
    try await wait(player) { !player.bufferedRanges.isEmpty }
    let landed = try #require(player.bufferedRanges.first)
    #expect(landed.lowerBound >= 2.4)
    #expect(landed.upperBound > 2.5)
    player.close()
    #expect(player.bufferedRanges.isEmpty)
  }

  #if (os(iOS) && targetEnvironment(simulator)) || os(macOS) || os(tvOS)
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func liveEventFinishesWithoutReconnecting() async throws {
      let url = try labURL("/event.m3u8?run=" + UUID().uuidString)
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(url, autoplay: true, decoding: .native)
      try await wait(player, timeout: .seconds(15)) {
        player.isLive && !player.bufferedRanges.isEmpty
      }
      let finish = url.appending(queryItems: [URLQueryItem(name: "finish", value: "1")])
      let (_, response) = try await URLSession.shared.data(from: finish)
      try #require((response as? HTTPURLResponse)?.statusCode == 204)
      try await wait(player, timeout: .seconds(18)) { player.state == .ended }
      #expect(!player.isLive)
      #expect((player.duration ?? 0) > 11)
      #expect(player.reconnectAttempts == 0)
    }
  #endif
}
