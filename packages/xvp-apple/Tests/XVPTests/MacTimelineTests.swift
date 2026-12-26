#if DEBUG && (os(macOS) || (os(tvOS) && targetEnvironment(simulator)))
  import AVFoundation
  import CryptoKit
  import Testing
  import XVP

  private struct Timeline: Decodable, Sendable {
    struct Frame: Decodable, Sendable {
      let time: Double
      let samples: Int
    }
    let path, sha256: String
    let video, audio: [Frame]
  }

  private actor TimelineCheck {
    let source: Timeline
    var video = 0
    var audio = 0
    var pcm = 0
    var worst = 0.0
    init(_ source: Timeline) { self.source = source }

    func compare(_ item: sending XVPDecodedSample) throws -> Bool {
      let expected: Timeline.Frame
      let pts: Double
      switch item {
      case .video(let frame, let hardware):
        try #require(!hardware && frame.imageBuffer != nil)
        try #require(video < source.video.count)
        expected = source.video[video]
        pts = frame.presentationTimeStamp.seconds
        video += 1
      case .audio(let sound):
        try #require(audio < source.audio.count)
        expected = source.audio[audio]
        try #require(sound.numSamples > 0 && sound.numSamples == expected.samples)
        pts = sound.presentationTimeStamp.seconds
        pcm += sound.numSamples
        audio += 1
      }
      try #require(pts.isFinite)
      worst = max(worst, abs(pts - expected.time))
      return true
    }

    func finish(_ report: XVPDecodeReport) {
      print(
        "XVP TIMELINE \(URL(filePath: source.path).lastPathComponent) video=\(video) audio=\(audio) pcm=\(pcm) worst=\(worst)"
      )
      #expect(report.reachedEnd)
      #expect(video == source.video.count && video == report.videoFrames)
      #expect(audio == source.audio.count && audio == report.audioBuffers)
      #expect(worst < 0.000002)
    }
  }

  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TIMELINES"] != nil))
    func fullReferenceTimelines() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_TIMELINES"])
      let data = try Data(contentsOf: URL(filePath: path))
      let items = try JSONDecoder().decode([Timeline].self, from: data)
      try #require(items.count == 4)
      var options = XVPOptions()
      options.hardware = false
      for input in items {
        let file = URL(filePath: input.path)
        let digest = SHA256.hash(data: try Data(contentsOf: file))
        try #require(digest.map { String(format: "%02x", $0) }.joined() == input.sha256)
        let check = TimelineCheck(input)
        let report = try await XVPMedia.consumeSamples(file, options: options) {
          (item: sending XVPDecodedSample) in
          try await check.compare(item)
        }
        await check.finish(report)
      }
    }
  }
#endif
