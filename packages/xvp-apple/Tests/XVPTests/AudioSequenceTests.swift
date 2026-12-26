#if DEBUG
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(arguments: [0, 4800])
    func joinedPCM(_ fade: Int) async throws {
      let a = try channelFile([12000, -7000])
      let b = try channelFile([-4000, 9000])
      defer {
        try? FileManager.default.removeItem(at: a)
        try? FileManager.default.removeItem(at: b)
      }
      // Distinct prefix and suffix expose accidental inclusion of trim samples.
      var bytes = try Data(contentsOf: a)
      bytes.resetBytes(in: 68..<(68 + 345 * 4))
      bytes.resetBytes(in: (68 + (345 + 18000) * 4)..<bytes.count)
      try bytes.write(to: a)
      let clip = XVPAudioSequence.Clip(a, frames: 345..<(345 + 18000))
      let sequence = try await XVPAudioSequence.prepare(
        [
          clip, .init(b, frames: 0..<21111), clip,
        ], crossfade: Double(fade) / 48000)
      // No dependence on source files after successful preload.
      try FileManager.default.removeItem(at: a)
      try FileManager.default.removeItem(at: b)
      let second = 18000 - fade
      let third = second + 21111 - fade
      #expect(sequence.offsets == [0, second, third])
      #expect(sequence.channels == 2 && sequence.sampleRate == 48000)
      #expect(sequence.frameCount == third + 18000)
      #expect(sequence.source.length == UInt64(56 + 8 * sequence.frameCount))
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      var pcm = [Int16]()
      var worst = 0.0
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        let time = sample.presentationTimeStamp.seconds
        worst = max(worst, abs(time - Double(pcm.count / 2) / 48000))
        try? sample.withAudioBufferList { list, _ in
          guard list.count == 1, let bytes = list[0].mData,
            Int(list[0].mDataByteSize) == sample.numSamples * 4
          else { return }
          pcm.append(
            contentsOf: UnsafeBufferPointer(
              start: bytes.assumingMemoryBound(to: Int16.self),
              count: 2 * sample.numSamples))
        }
      }
      try await player.open(sequence.source, autoplay: true)
      try await wait(player) { player.state == .ended }
      let frames = pcm.count / 2
      var peak = 0
      for i in 0..<frames {
        let factor: Double
        if i < second {
          factor = 0
        } else if i < second + fade {
          factor = Double(i - second) / Double(fade - 1)
        } else if i < third {
          factor = 1
        } else if i < third + fade {
          factor = 1 - Double(i - third) / Double(fade - 1)
        } else {
          factor = 0
        }
        let delta = Int((factor * 16000).rounded())
        peak = max(
          peak, abs(Int(pcm[2 * i]) - (12000 - delta)),
          abs(Int(pcm[2 * i + 1]) - (-7000 + delta)))
      }
      print(
        "XVP JOIN fade=\(fade) frames=\(frames) peak=\(peak) drift=\(worst) offsets=\(sequence.offsets)"
      )
      #expect(frames == third + 18000 && peak <= 1)
      #expect(worst < 0.000022)
    }

    @Test func rejectAudioSequence() async throws {
      let url = try channelFile([12000, -7000])
      let surround = try channelFile([1, 2, 3, 4, 5, 6])
      defer {
        try? FileManager.default.removeItem(at: url)
        try? FileManager.default.removeItem(at: surround)
      }
      let clip = XVPAudioSequence.Clip(url)
      let short = XVPAudioSequence.Clip(url, frames: 123..<623)
      let remote = try #require(URL(string: "https://example.invalid/clip.wav"))
      let cases: [([XVPAudioSequence.Clip], Double)] = [
        ([clip], 0), (Array(repeating: clip, count: 33), 0),
        ([clip, .init(url, frames: -1..<0)], 0),
        ([clip, .init(url, frames: 48000..<48001)], 0),
        ([clip, .init(surround)], 0), ([clip, .init(remote)], 0),
        ([clip, clip], .nan), ([clip, clip], 6), ([clip, clip], 0.00001),
        ([clip, short], 0.5), ([clip, short, clip], 0.01),
      ]
      for (clips, fade) in cases {
        await #expect(throws: XVPError.invalidSource) {
          try await XVPAudioSequence.prepare(clips, crossfade: fade)
        }
      }
      let task = Task { try await XVPAudioSequence.prepare([clip, clip]) }
      task.cancel()
      await #expect(throws: CancellationError.self) { try await task.value }
      let ok = try await XVPAudioSequence.prepare([clip, clip])
      #expect(ok.frameCount == 96000 && ok.offsets == [0, 48000])
    }

    #if os(macOS) || targetEnvironment(simulator)
      @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_SEQUENCE"] != nil))
      func losslessSequence() async throws {
        let dir = URL(filePath: try #require(ProcessInfo.processInfo.environment["XVP_SEQUENCE"]))
        let first = XVPAudioSequence.Clip(dir.appending(path: "stereo.flac"), frames: 1023..<21023)
        let second = XVPAudioSequence.Clip(dir.appending(path: "stereo.m4a"), frames: 7777..<32777)
        let mono = XVPAudioSequence.Clip(dir.appending(path: "mono.wav"))
        await #expect(throws: XVPError.invalidSource) {
          try await XVPAudioSequence.prepare([first, mono])
        }
        let pair = try await XVPAudioSequence.prepare([mono, mono], crossfade: 0.1)
        #expect(pair.channels == 1 && pair.frameCount == 83790 && pair.offsets == [0, 39690])
        let sequence = try await XVPAudioSequence.prepare([first, second])
        #expect(sequence.sampleRate == 44100 && sequence.offsets == [0, 20000])
        let player = XVPPlayer()
        player.isMuted = true
        defer {
          SoftwareOutput.observeSubmission = nil
          player.close()
        }
        for start in [0, 17640, 22050] {
          SoftwareOutput.observeSubmission = nil
          if start > 0 { try await player.open(sequence.source) }
          var frames = 0
          var mismatches = 0
          var worst = 0.0
          SoftwareOutput.observeSubmission = { [weak player] output, sample in
            guard player?.software === output else { return }
            let expected = Double(start + frames) / 44100
            worst = max(worst, abs(sample.presentationTimeStamp.seconds - expected))
            try? sample.withAudioBufferList { list, _ in
              guard list.count == 1, let bytes = list[0].mData,
                Int(list[0].mDataByteSize) == sample.numSamples * 4
              else { return }
              let pcm = bytes.assumingMemoryBound(to: Int16.self)
              for i in 0..<sample.numSamples {
                let n = start + frames
                let index = n < 20000 ? 1023 + n : 7777 + n - 20000
                if Int(pcm[2 * i]) != (index * 71) % 31001 - 15500
                  || Int(pcm[2 * i + 1]) != 12000 - (index * 11) % 24001
                {
                  mismatches += 1
                }
                frames += 1
              }
            }
          }
          if start == 0 {
            try await player.open(sequence.source, autoplay: true)
          } else {
            try await player.seek(to: Double(start) / 44100)
            player.play()
          }
          try await wait(player) { player.state == .ended }
          print(
            "XVP LOSSLESS start=\(start) frames=\(frames) mismatches=\(mismatches) drift=\(worst)")
          #expect(frames == 45000 - start && mismatches == 0)
          #expect(worst < 1 / 44100.0)
          player.close()
        }
      }
    #endif
  }
#endif
