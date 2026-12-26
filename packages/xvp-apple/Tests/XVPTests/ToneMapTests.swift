#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  private let directory = ProcessInfo.processInfo.environment["XVP_HDR"]

  extension CodecTests {
    @Test(.enabled(if: directory != nil))
    func toneMappedOutput() async throws {
      let dir = try #require(directory)
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var options = XVPOptions()
      options.toneMapToSDR = true
      // Same independent luminance and chromatic references as the Web test.
      for pq in [true, false] {
        let name = pq ? "smpte2084" : "arib-std-b67"
        let url = URL(filePath: dir).appending(path: name + ".mp4")
        let reference =
          pq
          ? [
            [0, 0, 0], [71, 71, 71], [188, 188, 188], [236, 236, 236], [255, 255, 255],
            [255, 255, 255], [255, 147, 111], [0, 197, 255],
          ]
          : [
            [0, 0, 0], [90, 90, 90], [159, 159, 159], [195, 195, 195], [216, 216, 216],
            [255, 255, 255], [195, 145, 128], [115, 162, 188],
          ]
        var maximum = 0
        var frames = 0
        var first = Set<Int>()
        var levels: [Int] = []
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, let pixels = sample.imageBuffer else { return }
          guard !output.progress.usesVideoToolbox,
            CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_32BGRA,
            CVPixelBufferGetWidth(pixels) == 256, CVPixelBufferGetHeight(pixels) == 96,
            let tag = CVBufferCopyAttachment(pixels, kCVImageBufferTransferFunctionKey, nil),
            CFEqual(tag, kCVImageBufferTransferFunction_sRGB),
            let primaries = CVBufferCopyAttachment(pixels, kCVImageBufferColorPrimariesKey, nil),
            CFEqual(primaries, kCVImageBufferColorPrimaries_ITU_R_709_2),
            CVBufferCopyAttachment(pixels, kCVImageBufferYCbCrMatrixKey, nil) == nil,
            CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess
          else {
            Issue.record("Expected software sRGB output")
            return
          }
          defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
          guard let base = CVPixelBufferGetBaseAddress(pixels)?.assumingMemoryBound(to: UInt8.self)
          else {
            Issue.record("Missing BGRA row")
            return
          }
          let pitch = CVPixelBufferGetBytesPerRow(pixels)
          let shift = sample.presentationTimeStamp.seconds >= 1 ? 1 : 0
          first.insert(shift)
          if shift == 0 { levels = [16, 48].map { Int(base[8 * pitch + 4 * $0 + 2]) } }
          for i in 0..<8 {
            let at = 48 * pitch + 4 * (16 + 32 * i)
            let expected = reference[(i + shift) % 8]
            for c in 0..<3 {
              maximum = max(maximum, abs(Int(base[at + 2 - c]) - expected[c]))
            }
            if base[at + 3] != 255 { Issue.record("Unexpected transparency") }
          }
          frames += 1
        }
        try await player.open(url, options: options)
        try await wait(player) { frames > 0 }
        #expect(player.usesSoftwareDecoding && player.state == .paused)
        try await player.seek(to: 1.25)
        try await wait(player) { first.contains(1) }
        let before = frames
        try await player.seek(to: 0)
        player.play()
        try await wait(player) { player.state == .ended }
        #expect(frames - before == 24)
        #expect(maximum <= 2 && first.count == 2)
        #expect(levels == (pq ? [138, 140] : [133, 134]))
        print("XVP SDR \(name) frames=\(frames) max=\(maximum) levels=\(levels)")
        player.close()
      }
    }

    @Test(.enabled(if: directory != nil))
    func masteringMetadata() async throws {
      let url = URL(filePath: try #require(directory)).appending(path: "hdr10.mp4")
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var options = XVPOptions()
      options.hardware = false
      let primaries: [UInt16] = [8500, 39850, 6550, 2300, 35400, 14600, 15635, 16450]
      let luminance: [UInt32] = [100_000_000, 50]
      let light: [UInt16] = [10_000, 3_000]
      func bytes<T: FixedWidthInteger>(_ values: [T]) -> Data {
        values.map(\.bigEndian).withUnsafeBytes { Data($0) }
      }
      let mastering = bytes(primaries) + bytes(luminance)
      let content = bytes(light)
      for mapped in [false, true] {
        options.toneMapToSDR = mapped
        var checked = 0
        var mismatches = 0
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, let pixels = sample.imageBuffer,
            let description = sample.formatDescription
          else { return }
          for (key, destination, expected) in [
            (
              kCVImageBufferMasteringDisplayColorVolumeKey,
              kCMFormatDescriptionExtension_MasteringDisplayColorVolume, mastering
            ),
            (
              kCVImageBufferContentLightLevelInfoKey,
              kCMFormatDescriptionExtension_ContentLightLevelInfo, content
            ),
          ] {
            var mode = CVAttachmentMode.shouldNotPropagate
            let raw = CVBufferCopyAttachment(pixels, key, &mode) as? Data
            let copied =
              CMFormatDescriptionGetExtension(description, extensionKey: destination) as? Data
            if checked == 0 {
              print("XVP HDR mapped=\(mapped) bytes=\(raw?.count ?? 0)/\(copied?.count ?? 0)")
            }
            if mapped
              ? raw != nil || copied != nil
              : raw != expected || copied != expected || mode != .shouldPropagate
            {
              mismatches += 1
            }
          }
          checked += 1
        }
        try await player.open(url, decoding: .software, options: options)
        try await wait(player) { checked > 0 }
        try await player.seek(to: 1.25)
        player.play()
        try await wait(player) { player.state == .ended }
        print("XVP HDR mapped=\(mapped) frames=\(checked) mismatches=\(mismatches)")
        #expect(checked >= 10 && mismatches == 0)
        player.close()
      }
    }

    @Test(.enabled(if: directory != nil))
    func dynamicCurves() async throws {
      let dir = URL(filePath: try #require(directory))
      let curves = try [0, 1].map { try Data(contentsOf: dir.appending(path: "curve-\($0).bin")) }
      try #require(curves[0] != curves[1])
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      for (name, mapped) in [("hdr-plus", false), ("hdr10", false), ("hdr-plus", true)] {
        let url = dir.appending(path: name + ".mp4")
        var options = XVPOptions()
        options.hardware = false
        options.toneMapToSDR = mapped
        var pictures = [0, 0]
        var received = 0
        var mismatches = 0
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, sample.imageBuffer != nil else { return }
          // hdrPair sets the curve by picture ordinal. The FFmpeg raw
          // HEVC remux timestamps picture 12 at 0.999996 seconds.
          let ordinal = pictures[0] + pictures[1]
          let index = ordinal < 12 ? 0 : 1
          if abs(sample.presentationTimeStamp.seconds - Double(ordinal) / 12) >= 0.0001 {
            Issue.record("Unexpected HDR picture timestamp")
          }
          let attachments =
            CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false)
            as? [[String: Any]]
          let message =
            attachments?.first?[kCMSampleAttachmentKey_HDR10PlusPerFrameData as String] as? Data
          let expected = name == "hdr-plus" && !mapped ? curves[index] : nil
          if message != nil { received += 1 }
          if message != expected { mismatches += 1 }
          pictures[index] += 1
        }
        try await player.open(url, autoplay: true, decoding: .software, options: options)
        try await wait(player) { player.state == .ended }
        print(
          "XVP CURVE \(name) SDR=\(mapped) halves=\(pictures) received=\(received) mismatches=\(mismatches)"
        )
        #expect(pictures == [12, 12] && mismatches == 0)
        player.close()
      }
    }

    @Test func toneMappingRejectsSDR() async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      var options = XVPOptions()
      options.toneMapToSDR = true
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      await #expect(throws: XVPError.self) {
        try await player.open(clip, options: options)
        player.play()
        try await wait(player) { player.progress.videoFrames > 0 || player.state == .ended }
      }
      #expect(player.progress.videoFrames == 0 && player.state == .failed)
      try await player.open(clip, decoding: .software)
      try await wait(player) { player.progress.videoFrames > 0 }
    }
  }
#endif
