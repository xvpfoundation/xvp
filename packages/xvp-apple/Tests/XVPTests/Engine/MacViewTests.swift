#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import XVP

  /// What a keyboard and VoiceOver find in a ``PlayerView`` on a Mac.
  @Suite(.serialized, .timeLimit(.minutes(1))) @MainActor final class MacViewTests {
    private struct Stalled: Error, CustomStringConvertible { let description: String }

    private let player = Player.undisturbed()
    private let window = Window(
      contentRect: CGRect(x: 0, y: 0, width: 640, height: 360),
      styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)

    /// One without a frame takes no keys by itself.
    private final class Window: NSPanel {
      override var canBecomeKey: Bool { true }
    }

    init() {
      player.isMuted = true
      window.isReleasedWhenClosed = false
      window.contentView = NSHostingView(
        rootView: PlayerView(player).environment(\.accessibilityEnabled, true)
          .environment(\.locale, Locale(identifier: "en")).frame(width: 640, height: 360))
    }

    isolated deinit {
      window.close()
      player.close()
    }

    private func wait(_ reason: String, until isTrue: () throws -> Bool) async throws {
      let deadline = ContinuousClock.now + .seconds(10)
      while try !isTrue() {
        guard ContinuousClock.now < deadline else { throw Stalled(description: reason) }
        try await Task.sleep(for: .milliseconds(10))
      }
    }

    /// Everything that VoiceOver finds.
    private func nodes(in parent: AnyObject) -> [AnyObject] {
      (parent.accessibilityChildren?() ?? []).flatMap { child in
        [child as AnyObject] + nodes(in: child as AnyObject)
      }
    }

    private func node(_ role: NSAccessibility.Role) throws -> AnyObject? {
      let view = try #require(window.contentView)
      view.layoutSubtreeIfNeeded()
      return nodes(in: view).first { $0.accessibilityRole?() == role }
    }

    private func press(_ key: Int, _ modifiers: NSEvent.ModifierFlags) throws {
      let text = String(try #require(UnicodeScalar(key)))
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: modifiers,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false,
          keyCode: 0))
      window.sendEvent(event)
    }

    @Test func theArrowsWorkAndSoDoesCapsLock() async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(clip)
      window.orderFrontRegardless()
      window.makeKey()
      let duration = try #require(player.duration)
      // This is how a Mac sends an arrow.
      let arrow: NSEvent.ModifierFlags = [.numericPad, .function]
      try await wait("right goes on") {
        try press(NSRightArrowFunctionKey, arrow)
        return player.currentTime > duration - 0.5
      }
      try press(NSLeftArrowFunctionKey, arrow)
      try await wait("left goes back") { player.currentTime < 0.5 }
      player.volume = 0.5
      try press(NSUpArrowFunctionKey, arrow.union(.capsLock))
      #expect(abs(player.volume - 0.55) < 0.001)
      try press(NSDownArrowFunctionKey, arrow)
      try press(NSDownArrowFunctionKey, arrow)
      #expect(abs(player.volume - 0.45) < 0.001)
      try press(0x6D, .capsLock)
      #expect(!player.isMuted)
      try press(0x6D, [])
      #expect(player.isMuted)
      // These belong to the application.
      for modifier in [NSEvent.ModifierFlags.command, .option, .control, .shift] {
        try press(NSUpArrowFunctionKey, arrow.union(modifier))
        try press(0x6D, modifier)
      }
      #expect(abs(player.volume - 0.45) < 0.001 && player.isMuted)
    }

    @Test func voiceOverSaysHowFarBehindLiveAViewerIs() async throws {
      var files = try await StreamMaker(duration: 60).files()
      for (name, data) in files where name.hasSuffix(".m3u8") {
        // Without its end, a list is that of a show.
        let list = String(decoding: data, as: UTF8.self).split(separator: "\n")
        files[name] = Data(
          list.filter { !$0.hasPrefix("#EXT-X-ENDLIST") && !$0.hasPrefix("#EXT-X-PLAYLIST-TYPE") }
            .joined(separator: "\n").utf8)
      }
      let server = try await MediaServer(files)
      func spoken() throws -> String? {
        try node(.slider).flatMap {
          ($0 as? NSObject)?.value(forKey: "accessibilityValueDescription") as? String
        }
      }
      try await player.open(server.url.appending(path: "index.m3u8"))
      let end = try #require(player.timeline).seekableRange.upperBound
      #expect(player.isLive)
      try await wait("is live") { try spoken() == "LIVE" }
      try await player.seek(to: end - 35.5)
      try await wait("is behind") { try spoken() == "0:35 from live" }
    }

    @Test func voiceOverSaysThatAFilmLoads() async throws {
      let server = try await MediaServer { _ in
        try? await Task.sleep(for: .seconds(30))
        return .status(404)
      }
      let opening = Task { try await player.open(server.url.appending(path: "film.mp4")) }
      defer { opening.cancel() }
      try await wait("has a name") {
        try node(.busyIndicator)?.accessibilityLabel?() == "Loading…"
      }
    }
  }
#endif
