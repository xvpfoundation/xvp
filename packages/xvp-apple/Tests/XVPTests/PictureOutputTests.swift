#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import CoreImage
  import Testing

  @testable import XVP

  private let pictures = ProcessInfo.processInfo.environment["XVP_SOUNDTRACK"]

  private func rgb(_ image: CGImage) throws -> [UInt8] {
    let context = try #require(
      CGContext(
        data: nil, width: 1, height: 1, bitsPerComponent: 8,
        bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
    let bytes = try #require(context.data).assumingMemoryBound(to: UInt8.self)
    return Array(UnsafeBufferPointer(start: bytes, count: 3))
  }

  extension CodecTests {
    @Test(.enabled(if: pictures != nil))
    func outputProfiles() async throws {
      let url = URL(filePath: try #require(pictures)).appending(path: "picture.mov")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      #expect(player.makePictureOutput(colorSpace: CGColorSpaceCreateDeviceGray()) == nil)
      let srgb = try #require(CGColorSpace(name: CGColorSpace.sRGB))
      let p3 = try #require(CGColorSpace(name: CGColorSpace.displayP3))
      let profile = try #require(p3.copyICCData())
      let custom = try #require(CGColorSpace(iccData: profile))
      let red = try #require(CGColor(colorSpace: srgb, components: [1, 0, 0, 1]))
      for destination in [srgb, p3, custom] {
        let sink = try #require(
          player.makePictureOutput(colorSpace: destination) { source in
            // Overlay a known sRGB patch on one half of a decoded gray frame.
            let box = source.extent.divided(atDistance: 64, from: .minXEdge).slice
            return CIImage(color: CIColor(cgColor: red)).cropped(to: box).composited(over: source)
          })
        try await player.open(url, decoding: .software)
        try await wait(player) { sink.latest != nil }
        let image = try #require(sink.latest).image
        let actual = try #require(image.colorSpace)
        #expect(CFEqual(actual, destination) && image.bitsPerComponent == 8)
        let context = try #require(
          CGContext(
            data: nil, width: 128, height: 64, bitsPerComponent: 8, bytesPerRow: 512,
            space: destination, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: 128, height: 64))
        let bytes = try #require(context.data).assumingMemoryBound(to: UInt8.self)
        let patch = (0..<3).map { Int(bytes[32 * 4 + $0]) }
        let gray = (0..<3).map { Int(bytes[96 * 4 + $0]) }
        let reference = CFEqual(srgb, destination) ? [255, 0, 0] : [234, 51, 35]
        let primary = try rgb(try #require(await player.snapshot(maximumSize: 128)))
        #expect(Int(primary.max() ?? 255) - Int(primary.min() ?? 0) <= 2)
        print("XVP COLOR patch=\(patch) expected=\(reference) gray=\(gray) primary=\(primary)")
        #expect(zip(patch, reference).allSatisfy { abs($0 - $1) <= 2 })
        #expect(gray[0] > 4 && gray.allSatisfy { abs($0 - gray[0]) <= 2 })
        player.close()
      }
    }

    @Test(.enabled(if: pictures != nil))
    func filterBackpressure() async throws {
      let url = URL(filePath: try #require(pictures)).appending(path: "picture.mov")
      let player = XVPPlayer()
      player.isMuted = true
      let gate = DispatchSemaphore(value: 0)
      defer {
        gate.signal()
        player.close()
      }
      #expect(player.makePictureOutput(maximumSize: 0) == nil)
      #expect(player.makePictureOutput(maximumSize: 4097) == nil)
      let sink = try #require(
        player.makePictureOutput(maximumSize: 64) { image in
          if Thread.isMainThread { Issue.record("Renderer on the main thread") }
          if gate.wait(timeout: .now() + 4) == .timedOut {
            Issue.record("Primary stalled behind filter")
          }
          gate.signal()
          let zero = CIVector(x: 0, y: 0, z: 0, w: 0)
          return image.applyingFilter(
            "CIColorMatrix", parameters: ["inputGVector": zero, "inputBVector": zero]
          ).clampedToExtent()
        })
      var options = XVPOptions()
      options.hardware = false
      try await player.open(url, autoplay: true, decoding: .software, options: options)
      try await wait(player) { player.currentTime > 0.8 }
      player.pause()
      let submitted = player.progress.videoFrames
      print(
        "XVP FILTER blocked submitted=\(submitted) superseded=\(sink.superseded) rendered=\(sink.rendered)"
      )
      #expect(submitted >= 19 && sink.superseded == submitted - 2 && sink.rendered == 0)
      // Reset while the old filter is still running. No old result or
      // queued picture may survive the seek, even if it completes later.
      try await player.seek(to: 2)
      try await wait(player) { player.progress.videoFrames > 0 }
      #expect(sink.latest == nil && sink.rendered == 0)
      gate.signal()
      try await wait(player) { sink.latest != nil }
      let frame = try #require(sink.latest)
      let color = try rgb(frame.image)
      print("XVP FILTER postseek=\(frame.time) pixel=\(color)")
      #expect(frame.time >= 2 && frame.image.width == 64 && frame.image.height == 32)
      #expect(color[0] > 80 && color[1] < 4 && color[2] < 4)
      #expect(sink.failures == 0)
      let unfiltered = try #require(player.makePictureOutput(maximumSize: 128))
      #expect(sink.latest == nil)
      try await player.seek(to: 0)
      try await wait(player) { unfiltered.latest != nil }
      let neutral = try rgb(try #require(unfiltered.latest).image)
      #expect(Int(neutral.max() ?? 255) - Int(neutral.min() ?? 0) <= 2)
      player.play()
      try await wait(player) { player.state == .ended }
      #expect(player.progress.videoFrames == 72 && player.progress.audioBuffers > 0)
      #expect(sink.latest == nil && unfiltered.latest == nil)
    }

    @Test(.enabled(if: pictures != nil))
    func filterLifetime() async throws {
      let url = URL(filePath: try #require(pictures)).appending(path: "picture.mov")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let output = try #require(player.makePictureOutput())
      let native = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(native, decoding: .native)
      try await player.seek(to: 0.5)
      #expect(output.latest == nil && output.rendered == 0)
      try await player.open(url, decoding: .software)
      try await wait(player) { output.latest != nil }
      player.close()
      #expect(output.latest == nil)
      weak var weakOutput: XVPPictureOutput?
      do {
        let next = try #require(player.makePictureOutput())
        weakOutput = next
      }
      #expect(weakOutput == nil)
    }
  }
#endif
