#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  private let boundaryPort = ProcessInfo.processInfo.environment["XVP_BOUNDARY_PORT"].flatMap(
    UInt16.init)

  private func luma(_ pixels: CVPixelBuffer) -> Int {
    guard
      CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
      CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess
    else { return -1 }
    defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
    guard let start = CVPixelBufferGetBaseAddressOfPlane(pixels, 0) else { return -1 }
    let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, 0)
    let offset = CVPixelBufferGetHeight(pixels) / 2 * stride + CVPixelBufferGetWidth(pixels) / 2
    return Int(start.load(fromByteOffset: offset, as: UInt8.self))
  }

  extension CodecTests {
    @Test(.enabled(if: boundaryPort != nil))
    func markedCodecBoundaries() async throws {
      let port = try #require(boundaryPort)
      let url = try #require(URL(string: "http://127.0.0.1:\(port)/boundary.mpd"))
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var options = XVPOptions()
      options.hardware = false
      var markers: [Int] = []
      var tones: [Int16] = []
      var stereoErrors = 0
      var pictures: [Int] = []
      var codecs: [String] = []
      var maxAudioError = 0.0
      var maxVideoError = 0.0
      let probe = MatrixProbe()
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        let time = sample.presentationTimeStamp.seconds
        if let image = sample.imageBuffer {
          maxVideoError = max(maxVideoError, abs(time - Double(pictures.count) / 24))
          if let codec = output.inventory?.tracks.first(where: { $0.kind == .video && $0.selected }
          )?.codec, codecs.last != codec {
            codecs.append(codec)
          }
          if pictures.count < 150 {
            pictures.append(luma(image))
            markers.append(probe.picture(image) ?? -1)
          }
        } else {
          maxAudioError = max(maxAudioError, abs(time - Double(tones.count) / 48000))
          guard tones.count + sample.numSamples <= 300000 else { return }
          try? sample.withAudioBufferList { list, _ in
            guard list.count == 1, let bytes = list[0].mData,
              list[0].mDataByteSize == sample.numSamples * 4
            else { return }
            let stereo = bytes.assumingMemoryBound(to: Int16.self)
            for i in 0..<sample.numSamples {
              tones.append(stereo[2 * i])
              if abs(Int(stereo[2 * i]) - Int(stereo[2 * i + 1])) > 1 { stereoErrors += 1 }
            }
          }
        }
      }
      try await player.open(url, autoplay: true, options: options)
      let connection = try #require(player.connection)
      try await wait(player, timeout: .seconds(10)) { player.state == .ended }
      let report = try #require(player.playbackReport())
      let data = try #require(
        JSONSerialization.jsonObject(with: Data(report.utf8)) as? [String: Any])
      let stalls = try #require(data["stalls"] as? Int)
      let stats = try #require(await player.statistics())
      let errors = markers.enumerated().filter { $0.element != $0.offset / 6 }.count
      let mismatches = pictures.enumerated().filter {
        abs($0.element - [81, 145, 41][min($0.offset / 48, 2)]) > 5
      }.count
      let different = tones.enumerated().filter {
        abs(Int($0.element) - Int(tones[$0.offset % 96000])) > 1
      }.count
      print(
        "XVP BOUNDARY codecs=\(codecs) pictures=\(pictures.count) luma=\(Set(pictures)) bad=\(mismatches) stampErrors=\(errors) audio=\(tones.count) peak=\(tones.max() ?? 0) differences=\(different) timing=\(maxVideoError)/\(maxAudioError) stalls=\(stalls) drops=\(stats.droppedFrames ?? -1)"
      )
      #expect(player.connection == connection && player.reconnectAttempts == 0)
      #expect(codecs == ["h264", "vp9", "h264"])
      #expect(pictures.count == 144 && errors == 0 && mismatches == 0)
      #expect(tones.count == 288000 && (tones.max() ?? 0) > 1024 && different == 0)
      #expect(stereoErrors == 0)
      #expect(maxAudioError < 0.000002 && maxVideoError < 0.000002)
      #expect(stalls == 0 && stats.droppedFrames == 0)
      var first: CVPixelBuffer?
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        if player?.software === output && first == nil { first = sample.imageBuffer }
      }
      for (seconds, expected) in [(2.25, 145), (4.25, 41), (0.25, 81)] {
        first = nil
        try await player.seek(to: seconds)
        try await wait(player) { first != nil }
        let pixel = try #require(first)
        let stamp = try #require(probe.picture(pixel))
        print(
          "XVP BOUNDARY seek=\(seconds) stamp=\(stamp) luma=\(luma(pixel)) state=\(player.state)")
        #expect(stamp == Int(seconds * 4) && abs(luma(pixel) - expected) <= 5)
        #expect(player.state == .paused && abs(player.currentTime - seconds) < 0.000002)
      }
      try await player.shutdown(timeout: .seconds(2))
      #expect(await player.statistics() == nil)
    }
  }
#endif
