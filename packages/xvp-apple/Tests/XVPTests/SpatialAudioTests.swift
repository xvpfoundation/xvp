#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(arguments: [-1.0, 1.0])
    func headphoneScene(direction: Double) async throws {
      let url = try channelFile([0, 0, 0, 0, 0, 0])
      defer { try? FileManager.default.removeItem(at: url) }
      // Alternate two independent sources. Leave four channels silent.
      var wav = try Data(contentsOf: url)
      wav.withUnsafeMutableBytes { raw in
        for i in 0..<48000 {
          let channel = i < 24000 ? 0 : 4
          let frequency = i < 24000 ? 1200.0 : 1500.0
          let sample = Int16(sin(2 * .pi * frequency * Double(i) / 48000) * 12000)
          raw.storeBytes(
            of: sample.littleEndian, toByteOffset: 68 + 12 * i + 2 * channel, as: Int16.self)
        }
      }
      try wav.write(to: url)
      let scene = try await XVPSpatialAudio.prepare(
        url,
        objects: [
          .init(channel: 0, x: direction, y: 0, z: 0, gain: 0.4),
          .init(channel: 4, x: -direction, y: 0, z: 0, gain: 0.4),
        ])
      #expect(scene.frameCount == 48000 && scene.sampleRate == 48000)
      #expect(scene.source.length == 384056)
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var pcm = [Int16]()
      var error = 0.0
      var start = 0.0
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        let time = sample.presentationTimeStamp.seconds
        error = max(error, abs(time - start - Double(pcm.count / 2) / 48000))
        try? sample.withAudioBufferList { list, _ in
          guard list.count == 1, let bytes = list[0].mData,
            Int(list[0].mDataByteSize) == sample.numSamples * 4
          else { return }
          pcm.append(
            contentsOf: UnsafeBufferPointer(
              start: bytes.assumingMemoryBound(to: Int16.self), count: 2 * sample.numSamples))
        }
      }
      try await player.open(scene.source, autoplay: true)
      try await wait(player) { player.state == .ended }
      try #require(pcm.count == 96000)
      func rms(_ at: Int, _ channel: Int) -> Double {
        var energy = 0.0
        for i in at..<(at + 12000) {
          let value = Double(pcm[2 * i + channel])
          energy += value * value
        }
        return sqrt(energy / 12000)
      }
      for (at, near) in [(6000, direction < 0 ? 0 : 1), (30000, direction < 0 ? 1 : 0)] {
        let a = rms(at, near)
        let b = rms(at, 1 - near)
        print("XVP SCENE direction=\(direction) offset=\(at) near=\(a) far=\(b) error=\(error)")
        #expect(a > 500 && b > 10 && a > 1.35 * b)
      }
      let reference = pcm
      start = 0.625
      pcm = []
      try await player.seek(to: start)
      try await wait(player) { !pcm.isEmpty }
      #expect(pcm.count <= 36000 && pcm.elementsEqual(reference.dropFirst(60000).prefix(pcm.count)))
      #expect(error < 0.000002)
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test func rejectInvalidScenes() async throws {
      let file = try channelFile([0, 0])
      defer { try? FileManager.default.removeItem(at: file) }
      let one = XVPSpatialAudio.Object(channel: 0, x: -1, y: 0, z: 0, gain: 0.75)
      let quiet = try await XVPSpatialAudio.prepare(file, objects: [one])
      #expect(quiet.frameCount == 48000)
      let invalid: [[XVPSpatialAudio.Object]] = [
        [], [one, one], [one, .init(channel: 1, x: 1, y: 0, z: 0, gain: 0.3)],
        [.init(channel: 2, x: 0, y: 0, z: 0, gain: 1)],
        [.init(channel: 1, x: .nan, y: 0, z: 0, gain: 1)],
      ]
      for objects in invalid {
        await #expect(throws: XVPError.invalidSource) {
          try await XVPSpatialAudio.prepare(file, objects: objects)
        }
      }
      let task = Task { try await XVPSpatialAudio.prepare(file, objects: [one]) }
      task.cancel()
      await #expect(throws: CancellationError.self) { try await task.value }
    }
  }
#endif
