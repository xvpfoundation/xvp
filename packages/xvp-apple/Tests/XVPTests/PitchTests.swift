#if DEBUG
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    #if os(macOS) || targetEnvironment(simulator)
      @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_ANGLES"] != nil))
      func transposedVideo() async throws {
        let file = URL(
          fileURLWithPath: try #require(ProcessInfo.processInfo.environment["XVP_ANGLES"]))
        let player = XVPPlayer()
        player.isMuted = true
        defer {
          player.close()
          SoftwareOutput.observeSubmission = nil
        }
        var settings = XVPOptions()
        settings.pitchSemitones = -12
        settings.audioTrack = 3
        settings.videoTrack = 2
        settings.hardware = false
        let probe = MatrixProbe(captureReference: true)
        probe.observe(player)
        try await player.open(file, autoplay: true, options: settings)
        #expect(player.setRate(1.5))
        try await wait(player) { player.state == .ended }
        let data = try #require(probe.capture)
        try #require(data.rate > 0 && data.left.count >= data.rate / 2)
        let window = data.left.dropFirst(data.rate / 8).prefix(data.rate / 4)
        let hz = zip(window, window.dropFirst()).filter { $0 <= 0 && $1 > 0 }.count * 4
        print(
          "XVP PITCH video hz=\(hz) frames=\(player.progress.videoFrames) audio=\(player.progress.audioBuffers) gap=\(probe.maximumAudioGap) \(probe.summary)"
        )
        #expect(abs(hz - 375) <= 8)
        #expect(player.progress.videoFrames == 144 && player.progress.audioBuffers >= 280)
        #expect(probe.changed && probe.orderedStamps && probe.maxStamp == 23)
        #expect(probe.maximumAudioGap < 0.001 && abs(probe.audioEnd - 6) < 0.03)
      }
    #endif

    @Test func transposedStereo() async throws {
      let file = try channelFile([0, 0])
      defer { try? FileManager.default.removeItem(at: file) }
      var data = try Data(contentsOf: file)
      let values = (0..<48000).flatMap { i -> [Int16] in
        let phase = Double(i) * 2 * Double.pi / 48000
        return [
          Int16(16000 * sin(375 * phase)).littleEndian,
          Int16(12000 * sin(750 * phase)).littleEndian,
        ]
      }
      values.withUnsafeBytes { data.replaceSubrange(68..<data.count, with: $0) }
      try data.write(to: file)
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      for shift in [-12.0, 12.0] {
        var settings = XVPOptions()
        settings.pitchSemitones = shift
        for seek in [false, true] {
          if seek {
            // Leave queued PCM and filter lookahead in a live worker.
            SoftwareOutput.observeSubmission = nil
            try await player.open(file, options: settings)
            try await wait(player) { player.progress.audioBuffers >= 3 }
          }
          var left: [Int16] = []
          var right: [Int16] = []
          var first: Double?
          var contiguous = true
          SoftwareOutput.observeSubmission = { [weak player] output, sample in
            guard player?.software === output else { return }
            let time = sample.presentationTimeStamp.seconds
            if first == nil { first = time }
            if abs(time - (first ?? 0) - Double(left.count) / 48000) > 0.000022 {
              contiguous = false
            }
            try? sample.withAudioBufferList { list, _ in
              guard list.count == 1, let bytes = list[0].mData,
                Int(list[0].mDataByteSize) == sample.numSamples * 4
              else { return }
              let pcm = bytes.assumingMemoryBound(to: Int16.self)
              for i in 0..<sample.numSamples {
                left.append(pcm[2 * i])
                right.append(pcm[2 * i + 1])
              }
            }
          }
          if seek {
            let worker = player.software?.worker
            try await player.seek(to: 0.25)
            #expect(worker != nil && worker == player.software?.worker)
            player.play()
          } else {
            try await player.open(file, autoplay: true, options: settings)
          }
          #expect(player.setRate(seek ? 1.5 : 1))
          try await wait(player) { player.state == .ended }
          let start = try #require(first)
          #expect(abs(start - (seek ? 0.25 : 0)) < 0.000022)
          #expect(contiguous)
          #expect(left.count == (seek ? 36000 : 48000))
          func hz(_ samples: [Int16]) -> Double {
            let part = samples.dropFirst(4800).prefix(24000)
            return Double(zip(part, part.dropFirst()).filter { $0 <= 0 && $1 > 0 }.count) * 2
          }
          let ratio = exp2(shift / 12)
          print(
            "XVP PITCH shift=\(shift) speed=\(player.preferredRate) pcm=\(left.count) start=\(start) hz=\(hz(left))/\(hz(right))"
          )
          #expect(abs(hz(left) - 375 * ratio) <= 4)
          #expect(abs(hz(right) - 750 * ratio) <= 4)
        }
        try await player.shutdown(timeout: .seconds(2))
      }
      for shift in [-13.0, 13, .infinity, .nan] {
        var settings = XVPOptions()
        settings.pitchSemitones = shift
        await #expect(throws: XVPError.invalidSource) {
          try await player.open(file, options: settings)
        }
      }
    }
  }
#endif
