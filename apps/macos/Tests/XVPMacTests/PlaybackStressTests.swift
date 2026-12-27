import AVFoundation
import AppKit
import ScreenCaptureKit
import Testing

@testable import MacUI

/// Run with a newline-separated list of local, seekable movies longer than 15 seconds.
@Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["XVP_STRESS_FILES"] != nil))
struct PlaybackStressTests {
  private var movies: [URL] {
    (ProcessInfo.processInfo.environment["XVP_STRESS_FILES"] ?? "").split(separator: "\n")
      .map { URL(filePath: String($0)) }
  }

  private func exercise(_ operation: (Session, PlayerWindowController) async throws -> Void)
    async throws
  {
    _ = NSApplication.shared
    try #require(!movies.isEmpty)
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    settings.addsNeighbors = false
    let session = Session(preferences: settings, isPrivate: true)
    session.player.isMuted = true
    let host = PlayerWindowController(session: session)
    defer { host.discard() }
    session.open([movies[0]])
    host.bringToFront()
    try await ready(session, movies[0])
    try await operation(session, host)
    #expect(session.failure == nil)
    #expect(NSApp.windows.compactMap { $0 as? PlayerWindow }.filter(\.isVisible).count == 1)
  }

  private func ready(_ session: Session, _ url: URL) async throws {
    for _ in 0..<120 {
      if session.url == url, session.canSeek, session.isPlaying, session.player.currentTime > 0.1 {
        break
      }
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(session.url == url)
    try #require(session.canSeek && session.isPlaying)
    try #require((session.player.duration ?? 0) > 15)
  }

  @Test func controlsAcrossWindowSizes() async throws {
    try await exercise { session, host in
      let window = host.window
      let panels = Session.Panel.allCases
      let widths: [CGFloat] = [340, 384, 445, 552, 615, 616, 617, 650, 760, 894, 980, 1100]
      session.chrome.hold(.keyboard, true)
      for step in 0..<72 {
        let w = widths[step % widths.count]
        let wide = PanelLayer.fitsBesideControls(in: w)
        let h = max(ceil(w * 9 / 16), step < 12 ? 192 : 340)
        window.setContentSize(NSSize(width: w, height: h))
        session.panel = step < 12 ? nil : panels[step % panels.count]
        session.preferences.controllerPlace = CGPoint(x: [0, 0.5, 1][(step / 12) % 3], y: 1)
        session.preferences.tools = step.isMultiple(of: 3) ? [] : Set(PlaybackTool.allCases)
        session.chrome.hide()
        #expect(session.chrome.isVisible)
        try await Task.sleep(for: .milliseconds(step == 12 ? 450 : 100))
        let frame = try #require(session.controlsFrame)
        let measured = try #require(window.contentView?.bounds)
        let video = try #require(videoLayer(in: window.contentView?.layer))
        try #require(abs(video.bounds.width - measured.width) <= 1, "Video at step \(step)")
        try #require(abs(video.bounds.height - measured.height) <= 1, "Video at step \(step)")
        let trailing = session.panel != nil && wide ? PanelLayer.width : 0
        try #require(
          frame.minX >= -1 && frame.maxX <= measured.width + 1, "step \(step) \(frame) \(measured)")
        try #require(
          frame.minY >= -1 && frame.maxY <= measured.height + 1, "step \(step) \(frame) \(measured)"
        )
        try #require(
          frame.width <= measured.width - trailing + 1, "step \(step) \(frame) \(measured)")
      }
      session.panel = nil
      session.chrome.hold(.keyboard, false)
      for _ in 0..<50 {
        session.chrome.hide()
        session.chrome.show()
      }
      #expect(session.chrome.isVisible)
    }
  }

  @Test func keyboardAndScrubbing() async throws {
    try await exercise { session, host in
      @MainActor func key(_ value: String, repeating: Bool = false) throws {
        let event = try #require(
          NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: host.window.windowNumber, context: nil, characters: value,
            charactersIgnoringModifiers: value, isARepeat: repeating, keyCode: 0))
        try #require(host.window.onKey(event))
      }
      let player = session.player
      for i in 0..<24 {
        try key("k")
        try key("k", repeating: true)
        try #require(!session.isPlaying)
        let muted = player.isMuted
        try key("m")
        try #require(player.isMuted != muted)
        try key("m")
        try #require(player.isMuted == muted)
        try key("]")
        try #require(player.rate > 1)
        try key("=")
        try #require(player.rate == 1)
        try key(" ")
        session.scrubbing.begin()
        for j in 0..<40 {
          session.scrubbing.move(to: Double((j * 7 + i) % 13))
          if j.isMultiple(of: 8) { try await Task.sleep(for: .milliseconds(8)) }
        }
        let target = Double(i % 11 + 1)
        session.scrubbing.move(to: target)
        session.scrubbing.end()
        for _ in 0..<50 where !session.isPlaying || abs(player.currentTime - target) > 0.75 {
          try await Task.sleep(for: .milliseconds(40))
        }
        try #require(session.isPlaying && !session.scrubbing.isActive)
        try #require(abs(player.currentTime - target) < 0.8)
        try await Task.sleep(for: .milliseconds(70))
      }
    }
  }

  @Test func switchMoviesDuringPlayback() async throws {
    try await exercise { session, host in
      for _ in 0..<3 {
        for movie in movies {
          session.open([movie])
          try await Task.sleep(for: .milliseconds(80))
          try await ready(session, movie)
          session.seek(to: 4, quietly: true)
          try await Task.sleep(for: .milliseconds(400))
          let first = session.player.currentTime
          let picture = try #require(
            await session.player.snapshot(), "After seeking in \(movie.lastPathComponent)")
          try await Task.sleep(for: .milliseconds(440))
          let next = try #require(
            await session.player.snapshot(), "During playback of \(movie.lastPathComponent)")
          try #require(session.player.currentTime > first + 0.1)
          try #require(picture.width == next.width && picture.height == next.height)
        }
      }
      for _ in 0..<10 {
        for movie in movies {
          session.open([movie])
          try await Task.sleep(for: .milliseconds(12))
        }
      }
      try await ready(session, try #require(movies.last))
      try await Task.sleep(for: .milliseconds(400))
      #expect(session.url == movies.last)
      #expect(session.isPlaying)
      #expect(host.window.isVisible)
    }
  }

  private func systemPanels() async throws -> [SCWindow] {
    let list = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    return list.windows.filter { $0.owningApplication?.bundleIdentifier == "com.apple.PIPAgent" }
  }

  @Test func resizeWhilePlayingInPictureInPicture() async throws {
    let output = ProcessInfo.processInfo.environment["XVP_PIP_CAPTURE"].map { URL(filePath: $0) }
    try await exercise { session, host in
      let player = session.player
      let pip = player.pictureInPicture
      for (index, movie) in movies.prefix(2).enumerated() {
        if index > 0 {
          session.open([movie])
          try await ready(session, movie)
        }
        for _ in 0..<100 where !pip.isPossible { try await Task.sleep(for: .milliseconds(50)) }
        try #require(pip.isPossible)
        try await Task.sleep(for: .milliseconds(400))
        let main = host.window.frame.size
        let image = try #require(session.pictureSize)
        let aspect = image.width / image.height
        let widths: [CGFloat] = aspect >= 1 ? [340, 880, 516] : [188, 360, 234]
        for round in 0..<3 {
          @MainActor func resize() async throws {
            let panel = try #require(
              NSApp.windows.first { $0.className.contains("PIPPanel") && $0.isVisible })
            for (n, width) in widths.enumerated() {
              for i in 1...8 {
                let w = panel.frame.width + (width - panel.frame.width) * CGFloat(i) / 8
                panel.setContentSize(NSSize(width: w, height: w / aspect))
                panel.layoutIfNeeded()
                try await Task.sleep(for: .milliseconds(22))
              }
              try await Task.sleep(for: .milliseconds(275))
              let size = try #require(panel.contentView?.bounds.size)
              try #require(abs(size.width - width) <= 1 && abs(size.height - width / aspect) <= 1)
              try #require(host.window.frame.size == main)
              if let output, round == 0 {
                try await capture(host.window, name: "Window-\(index)-\(n)", in: output)
              }
            }
          }
          let existing: [CGWindowID] = output == nil ? [] : try await systemPanels().map(\.windowID)
          let start = player.currentTime
          pip.start()
          try await Task.sleep(for: .milliseconds(960))
          try #require(pip.isActive && session.isPlaying)
          if let output, round == 0 {
            let newWindows = try await systemPanels().filter { !existing.contains($0.windowID) }
            try #require(newWindows.count == 1)
            try await capture(newWindows[0], name: "PiP-\(index)", in: output)
            if ProcessInfo.processInfo.environment["XVP_INSPECT_PIP"] == "1", index == 0 {
              player.pause()
              var frame = newWindows[0].frame
              for i in 0..<72 {
                try await Task.sleep(for: .milliseconds(500))
                guard
                  let actual = try await systemPanels().first(where: {
                    $0.windowID == newWindows[0].windowID
                  }),
                  actual.frame.size != frame.size
                else { continue }
                frame = actual.frame
                try await capture(actual, name: "Dragging-\(i)", in: output)
                try await capture(host.window, name: "Main-\(i)", in: output)
                try #require(host.window.frame.size == main)
              }
              player.play()
            }
          }
          try await resize()
          try #require(player.currentTime > start + 0.5)
          session.togglePlayback()
          let paused = player.currentTime
          try await Task.sleep(for: .milliseconds(220))
          try #require(!session.isPlaying && abs(paused - player.currentTime) < 0.1)
          session.togglePlayback()
          pip.stop()
          try await Task.sleep(for: .milliseconds(1050))
          try #require(!pip.isActive)
          try #require(
            !NSApp.windows.contains { $0.className.contains("PIPPanel") && $0.isVisible })
          if output != nil {
            let remaining = try await systemPanels().filter { !existing.contains($0.windowID) }
            try #require(remaining.isEmpty)
          }
          try #require(session.isPlaying && player.currentTime > paused)
          try #require(host.window.frame.size == main)
          try #require(session.url == movie)
        }
      }
    }
  }
}
