#if DEBUG
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    // Fixture synthesized independently of the decoder. WAVE_FORMAT_EXTENSIBLE,
    // stereo or 5.1 side, repeating an exact signed sample in each channel.
    func channelFile(_ samples: [Int16], quietMilliseconds: Int = 0) throws -> URL {
      let count = samples.count
      let length = count * 2 * 48000
      var wav = Data()
      func ascii(_ text: String) { wav.append(contentsOf: text.utf8) }
      func word(_ value: Int) {
        wav.append(UInt8(truncatingIfNeeded: value))
        wav.append(UInt8(truncatingIfNeeded: value >> 8))
      }
      func dword(_ value: Int) {
        word(value)
        word(value >> 16)
      }
      ascii("RIFF")
      dword(60 + length)
      ascii("WAVEfmt ")
      dword(40)
      word(65534)
      word(count)
      dword(48000)
      dword(length)
      word(count * 2)
      word(16)
      word(22)
      word(16)
      dword(count == 6 ? 0x60F : 3)
      wav.append(contentsOf: [1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113])
      ascii("data")
      dword(length)
      let block = Array(repeating: samples, count: 480).flatMap { $0 }.map { $0.littleEndian }
      let bytes = block.withUnsafeBytes { Data($0) }
      for _ in 0..<100 { wav.append(bytes) }
      if quietMilliseconds > 0 {
        let start = wav.count - length
        let size = quietMilliseconds * 48 * count * 2
        wav.replaceSubrange(start..<(start + size), with: Data(count: size))
      }
      let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".wav")
      try wav.write(to: url)
      return url
    }

    @Test func submittedStereoMix() async throws {
      let stereo = try channelFile([12000, -4000])
      defer { try? FileManager.default.removeItem(at: stereo) }
      let surround = try channelFile([1000, 2000, 3000, 4000, 5000, 6000])
      defer { try? FileManager.default.removeItem(at: surround) }
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }

      func check(_ input: URL, _ mix: XVPAudioMix, _ pair: [Int16]) async throws {
        var options = XVPOptions()
        options.audioMix = mix
        var observed: [Int16] = []
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, sample.imageBuffer == nil, observed.isEmpty else {
            return
          }
          try? sample.withAudioBufferList { list, _ in
            guard list.count == 1, let bytes = list[0].mData,
              Int(list[0].mDataByteSize) == sample.numSamples * 4, sample.numSamples > 1
            else { return }
            let pcm = bytes.assumingMemoryBound(to: Int16.self)
            observed = [pcm[0], pcm[1]]
          }
        }
        try await player.open(input, options: options)
        #expect(player.usesSoftwareDecoding && player.progress.outputChannels == 2)
        print("XVP MIX PCM \(observed) expected \(pair)")
        #expect(observed == pair)
        observed = []
        try await player.seek(to: 0.5)
        #expect(observed == pair)
        #expect(player.state == .paused && abs(player.currentTime - 0.5) < 0.03)
        player.play()
        try await wait(player) { player.currentTime > 0.6 }
        try await player.shutdown()
      }
      try await check(stereo, .init(), [12000, -4000])
      try await check(stereo, .init(left: [0, 1], right: [1, 0]), [-4000, 12000])
      try await check(stereo, .init(level: .replayGain(db: 12, peak: 0.5)), [24000, -8000])
      try await check(
        stereo, .init(level: .loudness(integratedLUFS: -14, targetLUFS: -20, peak: 0.5)),
        [6014, -2005])
      try await check(stereo, .init(dialogueDB: 6), [8009, -9])
      let amplitude = 32768.0 * 0.1 * sqrt(12000.0 / (32768.0 * 0.1))
      let compression = XVPAudioMix.Compression(thresholdDBFS: -20, ratio: 2, releaseMS: 100)
      try await check(
        stereo, .init(compression: compression),
        [Int16(amplitude.rounded()), Int16((-amplitude / 3).rounded())])
      let downmix = try XVPAudioMix(
        left: [0.5, 0, 0.25, 0, 0.25, 0], right: [0, 0.5, 0.25, 0, 0, 0.25])
      try await check(surround, downmix, [2500, 3250])
      var mismatch = XVPOptions()
      mismatch.audioMix = downmix
      await #expect(throws: XVPError.self) { try await player.open(stereo, options: mismatch) }
      #expect(player.state == .failed && player.progress.audioBuffers == 0)
      try await player.open(stereo, decoding: .software)
      mismatch.surround = true
      let worker = player.software?.worker
      await #expect(throws: XVPError.invalidSource) {
        try await player.open(surround, options: mismatch)
      }
      #expect(player.software?.worker == worker)
      mismatch.surround = false
      let options = mismatch
      let pending = Task { try await player.open(surround, options: options) }
      pending.cancel()
      await #expect(throws: CancellationError.self) { try await pending.value }
      #expect(player.software?.worker == worker)
      try await player.shutdown()
    }

    @Test func mixRejectsInvalidSettings() throws {
      #expect(throws: XVPError.invalidSource) { try XVPAudioMix(left: [1, -0.5]) }
      #expect(throws: XVPError.invalidSource) { try XVPAudioMix(right: [.nan, 0]) }
      #expect(throws: XVPError.invalidSource) { try XVPAudioMix(left: [0, 0, 1]) }
      #expect(throws: XVPError.invalidSource) { try XVPAudioMix(dialogueDB: 13) }
      #expect(throws: XVPError.invalidSource) {
        try XVPAudioMix(level: .replayGain(db: 0, peak: 0))
      }
      #expect(throws: XVPError.invalidSource) {
        try XVPAudioMix(compression: .init(thresholdDBFS: -10, ratio: 0.5, releaseMS: 10))
      }
    }
  }
#endif
