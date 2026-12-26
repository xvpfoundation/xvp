#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import XVP

  // Exercise an actual hosted player without routing events to another
  // application, changing focus outside the test or enabling VoiceOver.
  extension CodecTests {
    @Test(arguments: ["en-US", "fr-CA", "es-MX", "ar-EG", "de-DE"])
    func localizedReaderControls(region: String) async throws {
      _ = NSApplication.shared
      let file = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(file, decoding: .software)
      let duration = try #require(player.duration)
      let rtl = region == "ar-EG"
      let host = NSHostingView(
        rootView: XVPPlayerView(player, allowsPictureInPicture: false)
          .environment(\.accessibilityEnabled, true)
          .environment(\.locale, Locale(identifier: region))
          .environment(\.layoutDirection, rtl ? .rightToLeft : .leftToRight))
      let panel = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 360, height: 204),
        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
      panel.isReleasedWhenClosed = false
      defer { panel.close() }
      panel.contentView = host

      func controls(_ role: NSAccessibility.Role) -> [AnyObject] {
        host.layoutSubtreeIfNeeded()
        return (host.accessibilityChildren() ?? []).compactMap { element in
          let node = element as AnyObject
          return node.accessibilityRole?() == role ? node : nil
        }
      }
      func button(_ label: String) -> AnyObject? {
        controls(.button).first { $0.accessibilityLabel?() == label }
      }
      let play: String
      let pause: String
      let mute: String
      let unmute: String
      let position: String
      let hide: String
      let show: String
      switch region {
      case "fr-CA":
        mute = "Couper le son"
        (play, pause, unmute, position) = (
          "Lire", "Pause", "Rétablir le son", "Position de lecture"
        )
        (hide, show) = ("Masquer les commandes de lecture", "Afficher les commandes de lecture")
      case "es-MX":
        mute = "Silenciar"
        (play, pause, unmute, position) = (
          "Reproducir", "Pausar", "Activar sonido", "Posición de reproducción"
        )
        (hide, show) = ("Ocultar controles de reproducción", "Mostrar controles de reproducción")
      case "ar-EG":
        mute = "كتم الصوت"
        (play, pause, unmute, position) = ("تشغيل", "إيقاف مؤقت", "إلغاء كتم الصوت", "موضع التشغيل")
        (hide, show) = ("إخفاء عناصر التحكم في التشغيل", "إظهار عناصر التحكم في التشغيل")
      default:
        mute = "Mute"
        (play, pause, unmute, position) = ("Play", "Pause", "Unmute", "Playback position")
        (hide, show) = ("Hide playback controls", "Show playback controls")
      }
      try await wait(player) { controls(.slider).count == 1 && controls(.button).count == 3 }
      let labels = controls(.button).compactMap { $0.accessibilityLabel?() }
      print("XVP LABELS \(region) \(labels)")
      try #require(Set(labels) == [play, unmute, hide])
      let slider = try #require(controls(.slider).first)
      try #require(slider.accessibilityLabel?() == position)
      let rail = try #require(slider.accessibilityFrame?())
      let playFrame = try #require(button(play)?.accessibilityFrame?())
      let muteFrame = try #require(button(unmute)?.accessibilityFrame?())
      #expect(rail.width > 100 && !playFrame.intersects(rail) && !muteFrame.intersects(rail))
      #expect((playFrame.midX > muteFrame.midX) == rtl)
      // Exercise only the paused player's switch. Never touch system volume.
      try #require(button(unmute)?.accessibilityPerformPress?() == true)
      try await wait(player) { !player.isMuted && button(mute) != nil }
      try #require(button(mute)?.accessibilityPerformPress?() == true)
      try await wait(player) { player.isMuted && button(unmute) != nil }
      try #require(slider.accessibilityPerformIncrement?() == true)
      try await wait(player) {
        player.requestedPosition == nil && abs(player.currentTime - duration / 10) < 0.05
      }
      try #require(button(play)?.accessibilityPerformPress?() == true)
      try await wait(player) { button(pause) != nil && player.currentTime > duration / 10 + 0.1 }
      try #require(button(pause)?.accessibilityPerformPress?() == true)
      try await wait(player) { player.state == .paused }
      try #require(button(hide)?.accessibilityPerformPress?() == true)
      try await wait(player) { button(show) != nil && controls(.slider).isEmpty }
      try #require(button(show)?.accessibilityPerformPress?() == true)
      try await wait(player) { button(play) != nil && button(hide) != nil }
      #expect(player.isMuted && player.state == .paused)
    }

    @Test func inlineTransportActions() async throws {
      try await checkTransport(visible: false)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_APPKIT_SMOKE"] == "1"))
    func inlineGesturesAndFocus() async throws {
      try await checkTransport(visible: true)
    }

    private func checkTransport(visible: Bool) async throws {
      _ = NSApplication.shared
      let file = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(file, decoding: .software)
      let duration = try #require(player.duration)
      let host = NSHostingView(
        rootView: XVPPlayerView(player, allowsPictureInPicture: false)
          .playbackInputs(
            playPause: KeyboardShortcut("k", modifiers: [.command]),
            mute: KeyboardShortcut("m", modifiers: [.command, .shift]), longPress: .skip(seconds: 1)
          )
          .directionalSeeking()
          .environment(\.accessibilityEnabled, true)
          .environment(\.locale, Locale(identifier: "en_US")))
      let window = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 420, height: 236),
        styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      defer { window.close() }
      window.contentView = host
      window.hidesOnDeactivate = false
      if visible {
        let screen = try #require(NSScreen.screens.first).visibleFrame
        window.setFrameTopLeftPoint(NSPoint(x: screen.maxX - 440, y: screen.minY + 256))
        window.orderFrontRegardless()
        try await Task.sleep(for: .milliseconds(200))
      }

      func control(_ role: NSAccessibility.Role, _ label: String) -> AnyObject? {
        host.layoutSubtreeIfNeeded()
        for element in host.accessibilityChildren() ?? [] {
          let node = element as AnyObject
          if node.accessibilityRole?() == role, node.accessibilityLabel?() == label { return node }
        }
        return nil
      }

      try await wait(player) { control(.slider, "Playback position") != nil }
      let toggle = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: .command,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, characters: "k", charactersIgnoringModifiers: "k", isARepeat: false,
          keyCode: 40))
      try #require(window.performKeyEquivalent(with: toggle))
      try await wait(player) { player.wantsPlayback && player.currentTime > 0.1 }
      try #require(window.performKeyEquivalent(with: toggle))
      try await wait(player) { !player.wantsPlayback }
      try await player.seek(to: 0)
      try await wait(player) { control(.button, "Play") != nil }
      let slider = try #require(control(.slider, "Playback position"))
      let play = try #require(control(.button, "Play"))
      let mute = try #require(control(.button, "Unmute"))
      let rail = try #require(slider.accessibilityFrame?())
      for node in [play, mute] {
        let target = try #require(node.accessibilityFrame?())
        #expect(target.width >= 24 && target.height >= 24)
        #expect(!target.intersects(rail))
      }
      try #require(slider.accessibilityPerformIncrement?() == true)
      try await wait(player) {
        abs(player.currentTime - duration / 10) < 0.05 && player.requestedPosition == nil
      }
      try #require(play.accessibilityPerformPress?() == true)
      try await wait(player) {
        player.currentTime > duration / 10 + 0.1 && control(.button, "Pause") != nil
      }
      let pause = try #require(control(.button, "Pause"))
      try #require(pause.accessibilityPerformPress?() == true)
      try await wait(player) { !player.wantsPlayback }
      let hide = try #require(control(.button, "Hide playback controls"))
      try #require(hide.accessibilityPerformPress?() == true)
      try await wait(player) { control(.button, "Play") == nil }
      #expect(!window.performKeyEquivalent(with: toggle))
      let show = try #require(control(.button, "Show playback controls"))
      try #require(show.accessibilityPerformPress?() == true)
      try await wait(player) { control(.button, "Play") != nil }
      #expect(player.isMuted && player.state == .paused)
      guard visible else { return }
      let heldAt = player.currentTime
      func mouse(_ type: NSEvent.EventType) throws {
        let event = try #require(
          NSEvent.mouseEvent(
            with: type, location: NSPoint(x: 210, y: 145), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0))
        window.sendEvent(event)
      }
      try await Task.sleep(for: .milliseconds(200))
      try #require(window.isVisible && host.hitTest(NSPoint(x: 210, y: 145)) != nil)
      try mouse(.leftMouseDown)
      try await Task.sleep(for: .milliseconds(750))
      try mouse(.leftMouseUp)
      try await wait(player, timeout: .seconds(2)) {
        player.requestedPosition == nil && abs(player.currentTime - heldAt - 1) < 0.06
      }
      #expect(control(.button, "Play") != nil)
      #expect(player.state == .paused)
      func left(_ modifiers: NSEvent.ModifierFlags) throws {
        let arrow = "\u{f702}"
        let key = try #require(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: modifiers,
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: arrow, charactersIgnoringModifiers: arrow, isARepeat: false,
            keyCode: 123))
        window.sendEvent(key)
      }
      let held = player.currentTime
      try mouse(.leftMouseDown)
      try mouse(.leftMouseUp)
      try await wait(player) { control(.button, "Play") == nil }
      try left([])
      try await Task.sleep(for: .milliseconds(150))
      #expect(player.currentTime == held)
      try mouse(.leftMouseDown)
      try mouse(.leftMouseUp)
      try await wait(player) { control(.button, "Play") != nil }
      try left(.shift)
      try await Task.sleep(for: .milliseconds(150))
      #expect(player.currentTime == held)
      try left([])
      try await wait(player, timeout: .seconds(2)) {
        player.currentTime < 0.06 && player.requestedPosition == nil
      }
    }
  }
#endif
