#if DEBUG
  import AVFoundation
  import Synchronization
  import Testing

  @testable import XVP

  extension CodecTests {
    // IMA4 gives us short blocks on every Mac, without needing a TrueHD encoder.
    private func shortBlocks(_ url: URL, rate: Double) throws {
      let file = try AVAudioFile(
        forWriting: url,
        settings: [
          AVFormatIDKey: kAudioFormatAppleIMA4, AVSampleRateKey: rate, AVNumberOfChannelsKey: 2,
        ])
      let sound = try #require(
        AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: 48000))
      sound.frameLength = sound.frameCapacity
      let channels = try #require(sound.floatChannelData)
      for i in 0..<Int(sound.frameLength) {
        channels[0][i] = Float(i % 85) / 100
        channels[1][i] = -channels[0][i]
      }
      try file.write(from: sound)
    }

    @Test(arguments: [48000.0, 44100.0])
    func shortAudioBlocksKeepTheirSamplesAndClock(rate: Double) async throws {
      let url = URL.temporaryDirectory.appending(path: UUID().uuidString + ".aifc")
      defer { try? FileManager.default.removeItem(at: url) }
      try shortBlocks(url, rate: rate)
      var options = XVPOptions()
      // 125 ms lands between two samples at 44.1 kHz.
      options.audioDelay = 0.125

      // The sample reader still exposes the original 64-frame packets.
      let reference = Mutex(Data())
      let report = try await XVPMedia.decodeSamples(url, options: options) { sample in
        guard case .audio(let sound) = sample else { return true }
        try sound.withAudioBufferList { list, _ in
          let bytes = try #require(list.first?.mData)
          reference.withLock {
            $0.append(bytes.assumingMemoryBound(to: UInt8.self), count: Int(list[0].mDataByteSize))
          }
        }
        return true
      }
      // Apple's encoder writes one extra packet, leaving a partial batch at EOF.
      #expect(report.reachedEnd && report.audioBuffers == 751)
      let expected = reference.withLock { $0 }
      #expect(expected.count == 48064 * 4)

      let player = XVPPlayer()
      player.isMuted = true
      let previous = SoftwareOutput.observeSubmission
      defer {
        player.close()
        SoftwareOutput.observeSubmission = previous
      }
      var received = Data()
      var buffers = 0
      var contiguous = true
      SoftwareOutput.observeSubmission = { output, sample in
        previous?(output, sample)
        guard output === player.software, sample.imageBuffer == nil else { return }
        let start = options.audioDelay + Double(received.count / 4) / rate
        if abs(sample.presentationTimeStamp.seconds - start) > 0.000001 { contiguous = false }
        buffers += 1
        try? sample.withAudioBufferList { list, _ in
          if let bytes = list.first?.mData {
            received.append(
              bytes.assumingMemoryBound(to: UInt8.self), count: Int(list[0].mDataByteSize))
          }
        }
      }
      try await player.open(url, autoplay: true, decoding: .software, options: options)
      try await wait(player) { player.state == .ended }
      #expect(contiguous)
      #expect(received == expected)
      #expect(buffers < 150)
    }
  }
#endif
