#if os(macOS)
  import AVFoundation
  import AppKit
  import CoreGraphics
  import SwiftUI
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"),
      arguments: [false, true])
    func macDetachedRemotePicture(hardware: Bool) async throws {
      let url = try labURL("/media/mp4-h264-aac.mp4")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = hardware
      try await player.open(url, decoding: .software, options: options)
      let output = try #require(player.software)
      for time in [1.25, 3.25, 0.5] {
        try await player.seek(to: time)
        try #require(await player.snapshot() != nil)
        let pixels = try #require(output.pausedPreview(at: time))
        #expect(output.progress.usesVideoToolbox == hardware)
        #expect((1...(8 * 1024 * 1024)).contains(CVPixelBufferGetDataSize(pixels)))
        #expect(output.pausedPreview(at: time + 0.5) == nil)
        player.relieveMemoryPressure()
        #expect(output.pausedPreview(at: time) == nil)
        #expect(player.state == .paused && player.software === output)
      }
      try await player.seek(to: 2)
      try #require(await player.snapshot() != nil)
      try #require(output.pausedPreview(at: 2) != nil)
      player.play()
      try await wait(player) { player.currentTime > 2.2 }
      #expect(output.pausedPreview(at: 2) == nil)
      try await player.shutdown()
      #expect(output.worker == 0)
    }

    @Test func macSurfaceReplacementAndResize() {
      _ = NSApplication.shared
      let first = SampleView.Surface(frame: NSRect(x: 0, y: 0, width: 640, height: 360))
      let second = SampleView.Surface(frame: NSRect(x: 0, y: 0, width: 800, height: 450))
      first.wantsLayer = true
      second.wantsLayer = true
      let layer = AVSampleBufferDisplayLayer()
      first.attach(layer)
      first.layoutSubtreeIfNeeded()
      #expect(layer.frame == first.bounds)

      // SwiftUI can install a replacement view before dismantling the old one.
      second.attach(layer)
      first.attach(nil)
      second.layoutSubtreeIfNeeded()
      #expect(layer.superlayer === second.layer)
      #expect(layer.frame == second.bounds)
      second.attach(nil)
      #expect(layer.superlayer == nil)

      // The old view can return from full screen with the same SwiftUI
      // identity, even after its display layer has been detached.
      let window = NSWindow(
        contentRect: first.bounds, styleMask: [.titled], backing: .buffered,
        defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      window.contentView = first
      first.attach(layer)
      second.attach(layer)
      first.attach(layer)
      #expect(layer.superlayer === second.layer)
      second.attach(nil)
      #expect(layer.superlayer === first.layer)
      first.layoutSubtreeIfNeeded()
      #expect(layer.superlayer === first.layer)
      #expect(layer.frame == first.bounds)
      first.attach(nil)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func macPausedDVRWindowAdvances() async throws {
      let player = XVPPlayer()
      defer { player.close() }
      player.isMuted = true
      let url = try labURL("/live.m3u8")
      try await player.open(url, decoding: .native)
      let item = try #require(player.output.currentItem)
      // The embedding app controls whether a paused live stream keeps loading.
      item.canUseNetworkResourcesForLiveStreamingWhilePaused = true
      try await wait(player) { player.seekableRange != nil }
      let before = try #require(player.seekableRange)
      try await wait(player, timeout: .seconds(12)) {
        (player.seekableRange?.upperBound ?? 0) > before.upperBound
      }
      let after = try #require(player.seekableRange)
      #expect(!player.wantsPlayback && player.state == .paused)
      #expect(after.lowerBound >= before.lowerBound)
      let target = (after.lowerBound + after.upperBound) / 2
      try await player.seek(to: target)
      #expect(abs(player.currentTime - target) < 0.5)
      print("XVP Mac paused DVR \(before) to \(after), sought to \(player.currentTime)")
      player.close()
      #expect(player.seekableRange == nil)
    }

    @available(macOS 15, *)
    @Test(arguments: [false, true])
    func macFailureAfterAudioBeforeFirstPicture(playing: Bool) async throws {
      let url = try await delayedPictureClip()
      defer { try? FileManager.default.removeItem(at: url) }
      let player = XVPPlayer()
      defer { player.close() }
      player.isMuted = true
      let stream = player.events()
      try await player.open(url, autoplay: playing, decoding: .software)
      let first = try #require(player.software)
      let id = try #require(player.connection)
      try #require(first.audioBuffers > 0 && first.videoFrames == 0)
      try #require(player.options.hardware)
      // Inject the decoder/output fault at the same boundary as pump().
      player.sampleFailed(playing ? -4 : -6, output: first, connection: id)
      // Neither the old callback nor a stale connection may retire the replacement.
      let replacement = try #require(player.software)
      try #require(first !== replacement)
      player.sampleFailed(-4, output: first, connection: id)
      player.sampleFailed(-4, output: replacement, connection: id)
      try await wait(player) { replacement.audioBuffers > 0 }
      #expect(!player.options.hardware)
      #expect(player.wantsPlayback == playing)
      if !playing { player.play() }
      try await wait(player) { player.currentTime > 1.1 && player.progress.videoFrames > 0 }
      #expect(!player.progress.usesVideoToolbox)
      #expect(player.reconnectAttempts == 0)
      try await player.shutdown()
      var fallbacks = 0
      for await event in stream {
        if event.kind == .fallback { fallbacks += 1 }
        if case .finished = event.kind { break }
      }
      #expect(fallbacks == 1)
    }

    @Test func macSleepPreservesPlaybackIntent() async throws {
      let url = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      defer { player.close() }
      // The players of the other tests must not hear this.
      let center = NotificationCenter()
      let notifications = AudioNotifications(player: player, center: center)
      defer { withExtendedLifetime(notifications) {} }
      player.isMuted = true
      try await player.open(url, autoplay: true, decoding: .software)
      center.post(name: NSWorkspace.willSleepNotification, object: nil)
      #expect(!player.wantsPlayback)
      center.post(name: NSWorkspace.didWakeNotification, object: nil)
      try await wait(player) { player.currentTime > 0.1 && player.wantsPlayback }
      center.post(name: NSWorkspace.willSleepNotification, object: nil)
      player.pause()
      center.post(name: NSWorkspace.didWakeNotification, object: nil)
      #expect(!player.wantsPlayback)
    }

    /// Requires a logged-in desktop, the loopback lab and an unobscured window.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_DISPLAY"] == "1"))
    func macWindowPlayback() async throws {
      try await runWindowPlayback(requireDisplay: true)
    }

    /// Renderer and resize checks only. This never counts as a display run.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_APPKIT_SMOKE"] == "1"))
    func macWindowSmoke() async throws {
      try await runWindowPlayback(requireDisplay: false)
    }

    private func runWindowPlayback(requireDisplay: Bool) async throws {
      _ = NSApplication.shared
      let player = XVPPlayer()
      let visibility = WindowVisibility(requireDisplay: requireDisplay)
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 960, height: 540),
        styleMask: [.titled, .resizable], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.delegate = visibility
      window.title = "XVP · 1080p60 \(visibility.mode)"
      window.contentView = NSHostingView(rootView: XVPPlayerView(player, showsControls: false))
      window.center()
      window.orderFrontRegardless()
      defer {
        window.delegate = nil
        player.close()
        window.contentView = nil
        window.close()
      }
      try await visibility.begin(window)
      do {
        try await checkWindowPlayback(player, window: window, visibility: visibility)
        try await player.shutdown()
      } catch {
        try? await player.shutdown(timeout: .seconds(3))
        throw error
      }
    }

    private func checkWindowPlayback(
      _ player: XVPPlayer, window: NSWindow, visibility: WindowVisibility
    ) async throws {
      player.isMuted = true
      let url = try labURL("/network/multiplex.ts")
      var options = XVPOptions()
      options.hardware = true
      let start = ContinuousClock.now
      try await player.open(url, autoplay: true, options: options)
      try await wait(player) { player.progress.displayReady && player.currentTime > 0.1 }
      let ready = start.duration(to: .now)
      let layer = try #require(player.software?.layer)
      try #require(layer.superlayer != nil)
      try visibility.check(window)
      // The remuxed fixture has a timestamp gap at its six-second boundary.
      // Compare an isolated resize with one that coincides with the gap.
      let resizeAtLoop = ProcessInfo.processInfo.environment["XVP_MACOS_RESIZE_AT_LOOP"] == "1"
      let restoreSizeAt = resizeAtLoop ? 6 : 5
      for second in 1...12 {
        try await wait(player) { player.currentTime >= Double(second) }
        try visibility.check(window)
        try #require(layer.superlayer != nil && !layer.bounds.isEmpty && !layer.isHidden)
        let sample = try #require(await player.statistics())
        print(
          "XVP Mac \(visibility.mode) at \(second)s frames \(sample.videoFrames ?? -1), drops \(sample.droppedFrames ?? -1), input \(player.progress.videoFrames)"
        )
        if second == 3 { window.setContentSize(NSSize(width: 720, height: 405)) }
        if second == restoreSizeAt { window.setContentSize(NSSize(width: 960, height: 540)) }
      }
      let stats = try #require(await player.statistics())
      let total = try #require(stats.videoFrames)
      let drops = try #require(stats.droppedFrames)
      let elapsed = start.duration(to: .now)
      #expect(total >= 700)
      #expect(drops == 0)
      #expect(stats.corruptedFrames == 0)
      #expect(stats.reconnectAttempts == 0)
      #expect(player.software?.layer === layer)
      player.pause()
      let image = try #require(await player.snapshot(maximumSize: 480))
      #expect(image.width == 480)
      #expect(image.height == 270)
      try visibility.check(window)
      print(
        "XVP Mac \(visibility.mode) 1080p60 ready \(ready), elapsed \(elapsed), hardware \(player.progress.usesVideoToolbox), frames \(total), drops \(drops)"
      )
    }
  }
#endif
