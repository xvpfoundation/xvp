#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import CoreImage
  import CryptoKit
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test func pausedClockUsesNearestMicrosecond() {
      for us in [0, 1_041_667, 2_999_999, 3_000_000, 4_958_333] {
        let instant = SoftwareOutput.clockTime(Double(us) / 1e6)
        #expect(instant.value == Int64(us) && instant.timescale == 1_000_000)
      }
      #expect(SoftwareOutput.clockTime(119.0 / 24).value == 4_958_333)
      #expect(!SoftwareOutput.clockTime(.nan).isValid)
      #expect(!SoftwareOutput.clockTime(.greatestFiniteMagnitude).isValid)
    }

    private struct StampedClip: Decodable {
      let file, hash: String
      let pts: [Int]
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_FRAMES"] != nil))
    func stampedSeeks() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_FRAMES"])
      let folder = URL(fileURLWithPath: path, isDirectory: true)
      let clips = try JSONDecoder().decode(
        [StampedClip].self, from: Data(contentsOf: folder.appending(path: "index.json")))
      try #require(
        Set(clips.map(\.file)) == ["avc.mp4", "bframes.mp4", "vp9.webm", "rpza.mov", "h263.3gp"])
      for clip in clips {
        let url = folder.appending(path: clip.file)
        let hash = SHA256.hash(data: try Data(contentsOf: url)).map { String(format: "%02x", $0) }
          .joined()
        try #require(hash == clip.hash && clip.pts.count == 120)
        for route in [XVPPlayer.Decoding.software, .automatic] {
          do {
            try await checkStamps(url, clip.pts, route)
          } catch {
            Issue.record("Failed \(clip.file) \(route) \(error)")
          }
        }
        #if os(macOS)
          if clip.file == "avc.mp4" || clip.file == "bframes.mp4" {
            try await checkStamps(url, clip.pts, .software, hardware: true)
          }
        #endif
      }
    }

    private func checkStamps(
      _ url: URL, _ pts: [Int], _ route: XVPPlayer.Decoding, hardware: Bool = false
    ) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      var options = XVPOptions()
      options.hardware = hardware
      try await player.open(url, decoding: route, options: options)
      let reader = player.usesSoftwareDecoding
      if route == .software { try #require(reader) }
      var first: CVPixelBuffer?
      var wrongRoute = 0
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output, let pixels = sample.imageBuffer else { return }
        if first == nil { first = pixels }
        if output.progress.usesVideoToolbox != hardware { wrongRoute += 1 }
      }
      var targets = [pts[81], pts[17] - 1, pts[48] + 1, pts[72] - 1, pts[24], pts[119], 0]
      if ProcessInfo.processInfo.environment["XVP_ALL_FRAMES"] == "1" {
        // Coprime stride to visit all 120 stamps in nonsequential order.
        targets += pts.indices.map { pts[($0 * 47) % pts.count] }
      }
      for us in targets {
        let seconds = Double(us) / 1e6
        let target = try #require(pts.lastIndex { $0 <= us })
        var label = "\(url.lastPathComponent) \(route) reader=\(reader) us=\(us) expected=\(target)"
        if hardware { label += " videotoolbox" }
        first = nil
        let start = ContinuousClock.now
        try await player.seek(to: seconds)
        if reader { try await wait(player) { first != nil } }
        let elapsed = start.duration(to: .now)
        print("XVP STAMP \(label) seek=\(elapsed)")
        if let first {
          let image = await ThumbnailContext.render(CIImage(cvPixelBuffer: first), maximumSize: 176)
          let submitted = try stamp(image)
          #expect(submitted == target, "\(label) submitted")
        }
        let snapshot = try stamp(await player.snapshot())
        #expect(snapshot == target, "\(label) snapshot")
        #if os(macOS)
          print("XVP STAMP capture \(label) actual=\(snapshot) elapsed=\(start.duration(to: .now))")
        #endif
        let preview = try stamp(try await player.scrubPreview(at: seconds))
        #expect(preview == target, "\(label) preview")
        if target > 0 && target < 119 {
          let next = try #require(try await player.stepForward())
          let expected = Double(pts[target + 1]) / 1e6
          #expect(abs(next - expected) < 0.000001, "\(label) next")
          let forward = try stamp(await player.snapshot())
          #expect(forward == target + 1, "\(label) forward")
          try #require(try await player.stepBackward() != nil)
          let backward = try stamp(await player.snapshot())
          #expect(backward == target, "\(label) backward")
        }
      }
      #expect(wrongRoute == 0)
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif
