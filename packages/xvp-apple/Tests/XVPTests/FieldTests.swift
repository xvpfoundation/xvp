#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  private let fields = ProcessInfo.processInfo.environment["XVP_FIELDS"]

  extension CodecTests {
    @Test(.enabled(if: fields != nil), arguments: [false, true])
    func selectedFields(rgb: Bool) async throws {
      let dir = URL(filePath: try #require(fields))
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      for mode: XVPOptions.FieldProcessing in [
        .interpolateTop, .interpolateBottom, .filmTop, .filmBottom,
      ] {
        var options = XVPOptions()
        options.fieldProcessing = mode
        let film = mode == .filmTop || mode == .filmBottom
        let top = mode == .interpolateTop || mode == .filmTop
        let clip = film ? (top ? "film-top" : "film-bottom") : "fields"
        let name = rgb ? clip : "yuv-" + clip
        let format =
          rgb ? kCVPixelFormatType_32BGRA : kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        var stamps: [Int] = []
        var maximum = 0
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, let pixels = sample.imageBuffer else { return }
          guard !output.progress.usesVideoToolbox,
            CVPixelBufferGetPixelFormatType(pixels) == format,
            CVPixelBufferGetWidth(pixels) == 128, CVPixelBufferGetHeight(pixels) == 64,
            CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess
          else {
            Issue.record(
              "Expected software fields \(format), received \(CVPixelBufferGetPixelFormatType(pixels))"
            )
            return
          }
          defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
          let address =
            rgb
            ? CVPixelBufferGetBaseAddress(pixels) : CVPixelBufferGetBaseAddressOfPlane(pixels, 0)
          guard let base = address?.assumingMemoryBound(to: UInt8.self) else {
            Issue.record("Missing picture data")
            return
          }
          let stride =
            rgb
            ? CVPixelBufferGetBytesPerRow(pixels) : CVPixelBufferGetBytesPerRowOfPlane(pixels, 0)
          let time = sample.presentationTimeStamp.seconds
          let n = Int((time * 24).rounded())
          if abs(Double(n) / 24 - time) > 0.000002
            || abs(sample.duration.seconds - 1.0 / 24) > 0.000002
          {
            Issue.record("Unexpected picture time or duration at frame \(n)")
          }
          stamps.append(n)
          for y in 0..<64 {
            let line = top ? min(y, 62) : max(y, 1)
            let red = (n < 24) == top
            if rgb {
              let value = film ? 20 + n * 4 : 48 + 3 * line
              let offset = y * stride + 32 * 4
              let expected = [
                film || !red ? value : 0, film ? value : 0, film || red ? value : 0, 255,
              ]
              for c in 0..<4 {
                maximum = max(maximum, abs(Int(base[offset + c]) - expected[c]))
              }
              continue
            }
            let channel = red ? 0.299 : 0.114
            let luma = film ? Double(20 + n * 4) : Double(48 + 3 * line) * channel
            let code = Int((16 + 219 * luma / 255).rounded())
            maximum = max(maximum, abs(Int(base[y * stride + 32]) - code))
          }
        }
        try await player.open(dir.appending(path: name + ".mov"), options: options)
        try await wait(player) { !stamps.isEmpty }
        #expect(stamps.first == 0 && player.usesSoftwareDecoding)
        stamps.removeAll()
        // 34 is a reconstructed picture formed from adjacent source frames.
        try await player.seek(to: 1.425)
        try await wait(player) { !stamps.isEmpty }
        #expect(stamps.first == 34 && player.state == .paused)
        let next = try #require(try await player.stepForward())
        #expect(abs(next - 35.0 / 24) < 0.000002)
        let previous = try #require(try await player.stepBackward())
        #expect(abs(previous - 34.0 / 24) < 0.000002)
        stamps.removeAll()
        try await player.seek(to: 0)
        player.play()
        try await wait(player) { player.state == .ended }
        print("XVP FIELDS rgb=\(rgb) mode=\(mode) count=\(stamps.count) error=\(maximum)")
        #expect(stamps == Array(0..<48))
        #expect(maximum <= (rgb ? 0 : 1))
        player.close()
      }
    }

    @Test(.enabled(if: fields != nil))
    func fractionalFilm() async throws {
      let dir = URL(filePath: try #require(fields))
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var options = XVPOptions()
      options.fieldProcessing = .filmTop
      var count = 0
      var samples = 0
      var errors = 0
      var clock = 0.0
      var audioClock = 0.0
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        let time = sample.presentationTimeStamp.seconds
        guard let pixels = sample.imageBuffer else {
          audioClock = max(audioClock, abs(time - Double(samples) / 48000))
          samples += sample.numSamples
          return
        }
        let n = count
        count += 1
        let tick = 1001.0 / 24000
        clock = max(clock, abs(time - Double(n) * tick), abs(sample.duration.seconds - tick))
        guard CVPixelBufferGetPlaneCount(pixels) == 2, CVPixelBufferGetWidth(pixels) == 128,
          CVPixelBufferGetHeight(pixels) == 64,
          CVPixelBufferGetPixelFormatType(pixels)
            == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
          CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess
        else {
          Issue.record("Expected a writable decoder copy in NV12")
          return
        }
        defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
        for plane in 0...1 {
          guard
            let base = CVPixelBufferGetBaseAddressOfPlane(pixels, plane)?.assumingMemoryBound(
              to: UInt8.self)
          else {
            Issue.record("Missing plane")
            return
          }
          let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, plane)
          for y in 0..<CVPixelBufferGetHeightOfPlane(pixels, plane) {
            let at = y * stride + 32
            if plane == 0 {
              if Int(base[at]) != 24 + n * 4 { errors += 1 }
            } else if Int(base[at]) != 58 + n * 3 || Int(base[at + 1]) != 200 - n * 3 {
              errors += 1
            }
          }
        }
      }
      try await player.open(dir.appending(path: "fractional.mov"), autoplay: true, options: options)
      try await wait(player) { player.state == .ended }
      print(
        "XVP FILM pictures=\(count) samples=\(samples) errors=\(errors) clocks=\(clock)/\(audioClock)"
      )
      #expect(count == 48 && samples == 96096 && errors == 0)
      #expect(clock < 0.000002 && audioClock < 0.000002)
      player.close()
      SoftwareOutput.observeSubmission = nil
      await #expect(throws: XVPError.playbackFailed(code: -4)) {
        try await player.open(
          dir.appending(path: "incomplete.mov"), autoplay: true, options: options)
        try await wait(player) { player.state == .ended }
      }
      #expect(player.state == .failed)
    }

    // No field processing. The PCM clock must also stay sample-accurate
    // through the ordinary reader with the host's delay applied exactly once.
    @Test(.enabled(if: fields != nil))
    func pcmPacketBoundaries() async throws {
      let url = URL(filePath: try #require(fields)).appending(path: "fractional.mov")
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      for delay in [0, 6000] {
        var options = XVPOptions()
        options.hardware = false
        options.audioDelay = Double(delay) / 48000
        var packets = 0
        var samples = 0
        var mismatches = 0
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, sample.imageBuffer == nil else { return }
          let pts = sample.presentationTimeStamp
          if pts.timescale != 48000 || pts.value != Int64(samples + delay) { mismatches += 1 }
          packets += 1
          samples += sample.numSamples
        }
        try await player.open(url, autoplay: true, decoding: .software, options: options)
        try await wait(player) { player.state == .ended }
        print(
          "XVP PCM delay=\(delay) packets=\(packets) samples=\(samples) mismatches=\(mismatches)")
        #expect(samples == 96096 && packets > 1 && mismatches == 0)
        player.close()
      }
    }

    @Test(.enabled(if: fields != nil))
    func rejectWrongCadence() async throws {
      let url = URL(filePath: try #require(fields)).appending(path: "fields.mov")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.fieldProcessing = .filmTop
      await #expect(throws: XVPError.playbackFailed(code: -1)) {
        try await player.open(url, options: options)
      }
      #expect(player.progress.videoFrames == 0)
      try await player.open(url, decoding: .software)
      try await wait(player) { player.progress.videoFrames > 0 }
    }
  }
#endif
