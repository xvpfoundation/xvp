#if DEBUG && os(macOS)
  import AVFoundation
  import CryptoKit
  import Testing

  @testable import XVP

  // Read the same two luma rows from each decoder without converting to RGB.
  // Never recover from an incorrect picture by polling for a later one.
  private func indexOfPicture(_ pixels: CVPixelBuffer) -> Int? {
    guard CVPixelBufferGetWidth(pixels) == 176, CVPixelBufferGetHeight(pixels) == 144,
      CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
      CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess
    else { return nil }
    defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
    guard let plane = CVPixelBufferGetBaseAddressOfPlane(pixels, 0) else { return nil }
    let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, 0)
    var result = 0
    for bit in 0..<8 {
      let x = bit * 16 + 8
      let top = plane.load(fromByteOffset: 8 * stride + x, as: UInt8.self)
      let bottom = plane.load(fromByteOffset: 24 * stride + x, as: UInt8.self)
      guard abs(Int(top) - Int(bottom)) >= 128 else { return nil }
      if top > bottom { result |= 1 << bit }
    }
    return result
  }

  extension CodecTests {
    private struct SeekSource: Decodable {
      let file, hash: String
      let pts: [Int]
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_SEEKS"] != nil))
    func pairedMarkedSeeks() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_MACOS_SEEKS"])
      let folder = URL(filePath: path, directoryHint: .isDirectory)
      let inputs = try JSONDecoder().decode(
        [SeekSource].self, from: Data(contentsOf: folder.appending(path: "index.json")))
      let clips = inputs.filter { ["avc.mp4", "bframes.mp4"].contains($0.file) }
      try #require(clips.count == 2 && clips[0].file != clips[1].file)
      // Each route runs first, second and third twice per clip.
      let orders = [
        ["cpu", "vt", "native"], ["native", "vt", "cpu"], ["vt", "native", "cpu"],
        ["cpu", "native", "vt"], ["native", "cpu", "vt"], ["vt", "cpu", "native"],
      ]
      for clip in clips {
        let file = folder.appending(path: clip.file)
        let hash = SHA256.hash(data: try Data(contentsOf: file)).map { String(format: "%02x", $0) }
          .joined()
        try #require(hash == clip.hash && clip.pts.count == 120)
        for (round, order) in orders.enumerated() {
          for route in order {
            try await measureMarkedSeeks(file, clip, round, route)
          }
        }
      }
    }

    private func measureMarkedSeeks(_ file: URL, _ clip: SeekSource, _ round: Int, _ route: String)
      async throws
    {
      let reader = route != "native"
      let player = XVPPlayer()
      player.isMuted = true
      var options = XVPOptions()
      options.hardware = route != "cpu"
      var first: CVPixelBuffer?
      var wrongRoute = false
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      try await player.open(file, decoding: reader ? .software : .native, options: options)
      try #require(player.usesSoftwareDecoding == reader)
      let native = AVPlayerItemVideoOutput(outputSettings: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
      ])
      let item = player.output.currentItem
      if reader {
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, let pixels = sample.imageBuffer else { return }
          if output.progress.usesVideoToolbox != (route == "vt") { wrongRoute = true }
          if first == nil { first = pixels }
        }
      } else {
        try #require(item != nil)
        item?.add(native)
      }
      defer { if !reader { item?.remove(native) } }
      let counters = ProcessCounters()
      let cpu = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
      for step in 0..<20 {
        let target = ((round * 20 + step) * 47 + 81) % 120
        // Inside the same frame on both the rational and microsecond clocks.
        let seconds = Double(clip.pts[target] + 5000) / 1e6
        first = nil
        let start = CACurrentMediaTime()
        try await player.seek(to: seconds)
        let landed = CACurrentMediaTime()
        var actual: Int?
        while actual == nil {
          if let first {
            let verified: Int = try #require(indexOfPicture(first))
            actual = verified
          } else if !reader, let item {
            let time = item.currentTime()
            if native.hasNewPixelBuffer(forItemTime: time) {
              if #available(macOS 26, *) {
                let frame = native.pixelBufferAndDisplayTime(forItemTime: time)
                if let pixels = frame.pixelBuffer {
                  let verified: Int = try #require(pixels.withUnsafeBuffer { indexOfPicture($0) })
                  actual = verified
                }
              } else if let pixels = native.copyPixelBuffer(
                forItemTime: time, itemTimeForDisplay: nil)
              {
                let verified: Int = try #require(indexOfPicture(pixels))
                actual = verified
              }
            }
          }
          if actual == nil {
            try #require(CACurrentMediaTime() - start < 3, "Missing picture for \(route) \(target)")
            try await Task.sleep(for: .milliseconds(1))
          }
        }
        let end = CACurrentMediaTime()
        let picture = try #require(actual)
        print(
          "XVP SEEK \(clip.file) \(route) round=\(round) target=\(target) picture=\(picture) seekMS=\((landed-start)*1000) pictureMS=\((end-start)*1000)"
        )
        try #require(picture == target && !wrongRoute)
        try #require(
          player.state == .paused && player.usesSoftwareDecoding == reader
            && player.reconnectAttempts == 0)
      }
      let elapsed = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) - cpu
      print(
        "XVP COST \(clip.file) \(route) round=\(round) cpuNS=\(elapsed)"
          + ProcessCounters.report(since: counters))
      try await player.shutdown()
    }
  }
#endif
