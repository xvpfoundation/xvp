import AppKit
import SwiftUI
import Testing

@testable import XVPMac

// Exercise the accessibility actions on the actual SwiftUI controls. The
// window is never ordered on screen and this process needs no UI automation
// privileges. The player runs muted against a real file.
@MainActor
struct TransportTests {
  @Test(.timeLimit(.minutes(1)))
  func accessibleTransportAtMinimumWidth() async throws {
    _ = NSApplication.shared
    let clip = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../xvp-apple/Tests/XVPTests/Fixtures/Tracks.mkv").standardizedFileURL
    let playback = DesktopPlayback()
    let player = playback.player
    player.isMuted = true
    defer { playback.close() }
    playback.select(clip, autoplay: false)
    await playback.selection?.value
    let item = try #require(playback.source)
    await playback.load(item)
    try #require(player.state == .paused)
    let duration = try #require(player.duration)
    let host = NSHostingView(
      rootView: PlaybackBar(playback: playback)
        .environment(\.accessibilityEnabled, true)
        .environment(\.locale, Locale(identifier: "en_US")))
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 640, height: 88), styleMask: .borderless,
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    window.contentView = host

    // SwiftUI can supply lightweight nodes that implement individual
    // AppKit accessibility methods without the entire protocol.
    func control(_ role: NSAccessibility.Role, _ label: String) -> AnyObject? {
      host.layoutSubtreeIfNeeded()
      for element in host.accessibilityChildren() ?? [] {
        let node = element as AnyObject
        if node.accessibilityRole?() == role, node.accessibilityLabel?() == label { return node }
      }
      return nil
    }
    func wait(until ready: () -> Bool) async throws {
      let deadline = ContinuousClock.now + .seconds(5)
      while !ready() {
        try #require(ContinuousClock.now < deadline)
        try await Task.sleep(for: .milliseconds(20))
      }
    }

    try await wait { control(.slider, "Playback position") != nil }
    #expect(host.fittingSize.width <= 640)
    let timeline = try #require(control(.slider, "Playback position"))
    let volume = try #require(control(.slider, "Volume"))
    let rail = try #require(timeline.accessibilityFrame?())
    let sound = try #require(volume.accessibilityFrame?())
    #expect(rail.width > 500 && !rail.intersects(sound))
    try #require(timeline.accessibilityPerformIncrement?() == true)
    try await wait {
      abs(player.currentTime - duration / 10) < 0.05 && player.requestedPosition == nil
    }
    #expect(player.state == .paused && playback.actionError == nil)
    let play = try #require(control(.button, "Play"))
    let target = try #require(play.accessibilityFrame?())
    #expect(target.width >= 24 && target.height >= 24)
    try #require(play.accessibilityPerformPress?() == true)
    try await wait { player.currentTime > duration / 10 + 0.1 && control(.button, "Pause") != nil }
    let pause = try #require(control(.button, "Pause"))
    try #require(pause.accessibilityPerformPress?() == true)
    try await wait { !player.wantsPlayback }
    #expect(player.isMuted && playback.actionError == nil)
  }
}
