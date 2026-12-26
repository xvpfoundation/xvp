#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import CryptoKit
  import Foundation
  import Testing

  @testable import XVP

  // lab/apple/ios-reference.mjs supplies a private directory for one run.
  // Samples never enter the test log or the public measurement report.
  extension CodecTests {
    private struct Input: Decodable {
      let path, video, audio, sha256: String
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_REFERENCE"] != nil))
    func referencePlayback() async throws {
      try await compareReferences(headless: false)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_REFERENCE"] != nil))
    func referenceHeadless() async throws {
      try await compareReferences(headless: true)
    }

    private func compareReferences(headless: Bool) async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_REFERENCE"])
      let folder = URL(fileURLWithPath: path, isDirectory: true)
      let inputs = try JSONDecoder().decode(
        [Input].self, from: Data(contentsOf: folder.appending(path: "inputs.json")))
      try #require((1...512).contains(inputs.count))
      for (index, input) in inputs.enumerated() {
        do {
          let capture = try await captureReference(input, headless: headless)
          try JSONEncoder().encode(capture).write(
            to: folder.appending(path: "\(index).json"), options: .withoutOverwriting)
        } catch {
          Issue.record("Capture failed at index \(index): \(error)")
        }
      }
    }

    private func captureReference(_ input: Input, headless: Bool) async throws
      -> MatrixProbe.Capture
    {
      let url = URL(fileURLWithPath: input.path)
      let digest = SHA256.hash(data: try Data(contentsOf: url, options: .mappedIfSafe))
      try #require(digest.map { String(format: "%02x", $0) }.joined() == input.sha256)
      let probe = MatrixProbe(captureReference: true)
      var options = XVPOptions()
      options.hardware = false
      if headless {
        let prefix = try await XVPMedia.probeDecoding(url, options: options)
        try #require(prefix.videoToolboxFrames == 0)
        try #require((prefix.videoFrames > 0) == (input.video != "none"))
        try #require((prefix.audioBuffers > 0) == (input.audio != "none"))
        let report = try await XVPMedia.consumeSamples(url, options: options) {
          (item: sending XVPDecodedSample) in
          _ = await probe.accept(item)
          return await probe.needsMore(video: input.video != "none", audio: input.audio != "none")
        }
        try #require(report.videoToolboxFrames == 0 && !probe.unreadable)
        let tracks = report.media.tracks.filter(\.selected)
        try #require(tracks == prefix.media.tracks.filter(\.selected))
        try #require(
          tracks.filter { $0.kind == .video }.map(\.codec)
            == (input.video == "none" ? [] : [input.video]))
        try #require(
          tracks.filter { $0.kind == .audio }.map(\.codec)
            == (input.audio == "none" ? [] : [input.audio]))
        return try #require(probe.capture)
      }
      let player = XVPPlayer()
      player.isMuted = true
      probe.observe(player)
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      try await player.open(url, autoplay: true, decoding: .software, options: options)
      let tracks = try #require(player.media?.tracks.filter(\.selected))
      let video = tracks.filter { $0.kind == .video }.map(\.codec)
      let audio = tracks.filter { $0.kind == .audio }.map(\.codec)
      try #require(video == (input.video == "none" ? [] : [input.video]))
      try #require(audio == (input.audio == "none" ? [] : [input.audio]))
      try await wait(player) {
        player.state == .ended || !probe.needsMore(video: !video.isEmpty, audio: !audio.isEmpty)
      }
      try #require(!probe.usedVideoToolbox && !probe.unreadable && player.reconnectAttempts == 0)
      try await player.shutdown(timeout: .seconds(3))
      return try #require(probe.capture)
    }
  }

  extension MatrixProbe {
    fileprivate func needsMore(video: Bool, audio: Bool) -> Bool {
      let pictures = !video || capture?.pictures.count == 3
      let sound = !audio || (pcmSeconds >= 0.4 && signalSeconds >= 0.02)
      return !unreadable && !(pictures && sound)
    }
  }
#endif
