#if DEBUG && os(macOS)
  import AVFoundation
  import AppKit
  import CoreImage
  import IOSurface
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_APPKIT_SMOKE"] == "1"),
      arguments: [false, true])
    func retainedSurfaceIdentity(_ hardware: Bool) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await checkSurfaces(clip, hardware: hardware, width: 320)
      if let uhd = ProcessInfo.processInfo.environment["XVP_SURFACE_4K"] {
        try await checkSurfaces(URL(filePath: uhd), hardware: hardware, width: 3840)
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_APPKIT_SMOKE"] == "1"))
    func screenProfilePictures() async throws {
      _ = NSApplication.shared
      let screens = NSScreen.screens
      try #require(!screens.isEmpty)
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let srgb = try #require(CGColorSpace(name: CGColorSpace.sRGB))
      let values: [[CGFloat]] = [
        [0.8, 0.2, 0.2, 1], [0.2, 0.8, 0.2, 1], [0.2, 0.2, 0.8, 1],
        [0.7, 0.65, 0.45, 1], [0.35, 0.35, 0.35, 1], [0.85, 0.85, 0.85, 1],
      ]
      let colors = try values.map { components in
        try #require(CGColor(colorSpace: srgb, components: components))
      }
      for (index, screen) in screens.enumerated() {
        let destination = try #require(screen.colorSpace?.cgColorSpace)
        let sink = try #require(
          player.makePictureOutput(colorSpace: destination) { input in
            var image = input
            for (i, color) in colors.enumerated() {
              let box = CGRect(x: 32 * i, y: 0, width: 32, height: 180)
              image = CIImage(color: CIColor(cgColor: color)).cropped(to: box)
                .composited(over: image)
            }
            return image
          })
        try await player.open(clip, decoding: .software)
        for t in [0.0, 1.5] {
          if t > 0 { try await player.seek(to: t) }
          try await wait(player) { sink.latest != nil || sink.failures > 0 }
          let frame = try #require(sink.latest)
          let image = frame.image
          try #require(image.width == 320 && image.height == 180)
          #expect(frame.time >= t && sink.failures == 0)
          let actual = try #require(image.colorSpace)
          #expect(CFEqual(actual, destination))
          let context = try #require(
            CGContext(
              data: nil, width: 320, height: 180, bitsPerComponent: 8, bytesPerRow: 1280,
              space: destination, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
          context.draw(image, in: CGRect(x: 0, y: 0, width: 320, height: 180))
          let bytes = try #require(context.data).assumingMemoryBound(to: UInt8.self)
          var worst = 0
          for (i, color) in colors.enumerated() {
            let reference = try #require(
              color.converted(to: destination, intent: .defaultIntent, options: nil)?.components)
            try #require(reference.count == 4)
            for c in 0..<3 {
              let expected = Int((min(1, max(0, reference[c])) * 255).rounded())
              let value = Int(bytes[90 * 1280 + (32 * i + 16) * 4 + c])
              worst = max(worst, abs(expected - value))
            }
          }
          print("XVP SCREEN PROFILE index=\(index) time=\(frame.time) maxError=\(worst)")
          #expect(worst <= 2)
        }
        player.close()
        #expect(sink.latest == nil)
      }
    }

    func panel(_ layer: CALayer, on display: NSScreen) throws -> NSPanel {
      let window = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 320, height: 180),
        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      let view = try #require(window.contentView)
      view.wantsLayer = true
      let host = try #require(view.layer)
      layer.frame = view.bounds
      window.hidesOnDeactivate = false
      let screen = display.visibleFrame
      window.setFrameTopLeftPoint(NSPoint(x: screen.maxX - 340, y: screen.minY + 200))
      window.orderFrontRegardless()
      host.addSublayer(layer)
      CATransaction.flush()
      return window
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_APPKIT_SMOKE"] == "1"))
    func viewDisplayRate() async throws {
      _ = NSApplication.shared
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try #require(!player.prefersMatchingDisplayRate && player.displayTiming == nil)
      player.prefersMatchingDisplayRate = true
      try await player.open(clip, decoding: .software)
      let layer = try #require(player.software?.layer)
      let screens = NSScreen.screens
      let window = try panel(layer, on: #require(screens.first))
      defer {
        layer.removeFromSuperlayer()
        window.close()
      }
      player.play()
      for (speed, expected): (Float, Float) in [(1, 48), (1.25, 60)] {
        if speed != 1 {
          if screens.count > 1 {
            let frame = screens[1].visibleFrame
            window.setFrameTopLeftPoint(NSPoint(x: frame.maxX - 340, y: frame.minY + 200))
            try await wait(player) { window.screen === screens[1] }
          }
          try #require(player.setRate(speed))
        }
        try await wait(player, timeout: .seconds(3)) {
          guard let timing = player.displayTiming else { return false }
          return timing.preferredHz == expected && timing.callbacks >= 24
        }
        let timing = try #require(player.displayTiming)
        let actual = try #require(timing.observedHz)
        let screen = try #require(window.screen)
        print(
          "XVP LINK source=\(timing.sourceFPS) speed=\(speed) preferred=\(expected) max=\(screen.maximumFramesPerSecond) observed=\(actual) gap=\(timing.longestInterval)"
        )
        #expect(timing.sourceFPS == 24 && actual > 0 && timing.longestInterval > 0)
      }
      let at = player.currentTime
      player.prefersMatchingDisplayRate = false
      try await wait(player) { player.displayTiming == nil && player.currentTime > at }
      player.pause()
      try await player.shutdown(timeout: .seconds(2))
      #expect(player.displayTiming == nil)
    }

    // Actual callback delivery is a separate gate from installing a hint.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MAC_RATES"] != nil))
    func macCallbackMatrix() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_MAC_RATES"])
      let folder = URL(filePath: path, directoryHint: .isDirectory)
      _ = NSApplication.shared
      let screens = NSScreen.screens
      try #require(!screens.isEmpty)
      for (index, screen) in screens.prefix(2).enumerated() {
        let rates = [24, 25, 30, 50, 60, 120]
        for fps in index == 0 ? rates : Array(rates.reversed()) {
          do {
            try await measureRate(folder.appending(path: "\(fps).mp4"), fps, on: screen)
          } catch {
            Issue.record("Display \(index) at \(fps) fps failed with \(error)")
          }
        }
      }
    }

    private func measureRate(_ url: URL, _ fps: Int, on screen: NSScreen) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      player.prefersMatchingDisplayRate = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = true
      try await player.open(url, decoding: .software, options: options)
      let layer = try #require(player.software?.layer)
      let window = try panel(layer, on: screen)
      defer {
        layer.removeFromSuperlayer()
        window.close()
      }
      player.play()
      do {
        try await wait(player, timeout: .seconds(4)) {
          player.currentTime >= 2.5 && (player.displayTiming?.callbacks ?? 0) >= 24
        }
      } catch {
        let drops = await player.statistics()?.droppedFrames
        print(
          "XVP HZ timeout max=\(screen.maximumFramesPerSecond) input=\(fps) state=\(player.state) time=\(player.currentTime) submitted=\(player.progress.videoFrames) drops=\(drops ?? -1) callbacks=\(player.displayTiming?.callbacks ?? 0) source=\(player.software?.sourceFPS ?? 0)"
        )
        throw error
      }
      let timing = try #require(player.displayTiming)
      let observed = try #require(timing.observedHz)
      let stats = try #require(await player.statistics())
      let drops = try #require(stats.droppedFrames)
      let hint = Double(timing.preferredHz)
      let expected = Double(fps < 40 ? fps * 2 : fps)
      let actual = window.screen
      print(
        "XVP HZ max=\(screen.maximumFramesPerSecond) input=\(fps) measured=\(timing.sourceFPS) hint=\(hint) observed=\(observed) gap=\(timing.longestInterval) callbacks=\(timing.callbacks) drops=\(drops) vt=\(player.progress.usesVideoToolbox)"
      )
      #expect(actual === screen && window.isVisible && player.progress.displayReady)
      #expect(player.progress.usesVideoToolbox)
      #expect(timing.sourceFPS == Float(fps) && hint == expected)
      #expect(abs(observed - expected) <= expected * 0.01)
      #expect(timing.longestInterval <= 0.05)
      #expect(drops == 0 && stats.corruptedFrames == 0)
      player.pause()
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_DUAL_DISPLAY"] != nil))
    func independentScreens() async throws {
      _ = NSApplication.shared
      let screens = NSScreen.screens
      try #require(screens.count >= 2)
      let folder = try #require(ProcessInfo.processInfo.environment["XVP_DUAL_DISPLAY"])
      let file = URL(filePath: folder, directoryHint: .isDirectory).appending(path: "bframes.mp4")
      let first = XVPPlayer()
      let second = XVPPlayer()
      first.isMuted = true
      second.isMuted = true
      defer {
        first.close()
        second.close()
      }
      var options = XVPOptions()
      options.hardware = false
      try await first.open(file, decoding: .software, options: options)
      options.hardware = true
      try await second.open(file, decoding: .software, options: options)
      let a = try #require(first.software)
      let b = try #require(second.software)
      let left = try panel(a.layer, on: screens[0])
      defer { left.close() }
      let right = try panel(b.layer, on: screens[1])
      defer { right.close() }
      func check(_ player: XVPPlayer, _ output: SoftwareOutput, _ mark: Int) async throws {
        try await wait(player, timeout: .seconds(2)) { output.displayedPicture() != nil }
        let pixels = try #require(output.displayedPicture())
        let frame = await ThumbnailContext.render(CIImage(cvPixelBuffer: pixels), maximumSize: 176)
        let actual = try stamp(frame)
        print(
          "XVP DUAL hardware=\(player.progress.usesVideoToolbox) expected=\(mark) observed=\(actual)"
        )
        #expect(actual == mark)
      }
      try await first.seek(to: 0.5)
      try await second.seek(to: 3)
      try await check(first, a, 12)
      try await check(second, b, 72)
      first.play()
      second.play()
      try await wait(first) { first.currentTime >= 1 && second.currentTime >= 3.5 }
      #expect(left.screen === screens[0] && right.screen === screens[1])
      #expect(!first.progress.usesVideoToolbox && second.progress.usesVideoToolbox)
      second.pause()
      try await second.seek(to: 1.5)
      let start = first.currentTime
      try await wait(first) { first.currentTime > start + 0.2 }
      try await check(second, b, 36)
      first.pause()
      try await first.seek(to: 4)
      try await check(first, a, 96)
      try await first.shutdown(timeout: .seconds(2))
      left.orderOut(nil)
      try await check(second, b, 36)
      second.play()
      try await wait(second) { second.currentTime > 2 }
      try await second.shutdown(timeout: .seconds(2))
    }

    private func checkSurfaces(_ clip: URL, hardware: Bool, width: Int) async throws {
      var options = XVPOptions()
      options.hardware = hardware
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(clip, decoding: .software, options: options)
      let renderer = try #require(player.software)
      let layer = renderer.layer
      _ = NSApplication.shared
      let window = try panel(layer, on: #require(NSScreen.screens.first))
      defer {
        layer.removeFromSuperlayer()
        window.close()
      }
      try #require(SoftwareOutput.observeSubmission == nil)
      weak var submitted: CVPixelBuffer?
      var count = 0
      SoftwareOutput.observeSubmission = { output, sample in
        if output === renderer, let pixels = sample.imageBuffer {
          count += 1
          submitted = pixels
        }
      }
      defer { SoftwareOutput.observeSubmission = nil }
      var wrappers = 0
      var bytes = 0
      for time in [1.0, 0.25, 2.0, 0, 3.25, 1.5, 2.5, 0.5] {
        let before = count
        submitted = nil
        try await player.seek(to: time)
        print("XVP SURFACE target=\(time) hardware=\(hardware)")
        try await wait(player, timeout: .seconds(2)) {
          count > before && renderer.displayedPicture() != nil
        }
        let source = try #require(submitted)
        let display = try #require(layer.sampleBufferRenderer.displayedPixelBuffer())
        try #require(CVPixelBufferGetWidth(source) == width)
        try #require(CVPixelBufferGetHeight(source) == width * 9 / 16)
        let sourceSurface = try #require(CVPixelBufferGetIOSurface(source)).takeUnretainedValue()
        let displaySurface = try #require(CVPixelBufferGetIOSurface(display)).takeUnretainedValue()
        try #require(IOSurfaceGetID(sourceSurface) == IOSurfaceGetID(displaySurface))
        if source !== display { wrappers += 1 }
        bytes = max(bytes, IOSurfaceGetAllocSize(sourceSurface))
        #expect(count == before + 1)
        #expect(player.progress.usesVideoToolbox == hardware)
        #expect(player.progress.compositedFrames == 0)
      }
      print(
        "XVP SURFACE width=\(width) hardware=\(hardware) samples=\(count) wrappers=\(wrappers) maxBytes=\(bytes)"
      )
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif
