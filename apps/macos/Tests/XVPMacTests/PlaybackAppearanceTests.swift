import AppKit
import ScreenCaptureKit
import SwiftUI
import Testing

@testable import MacUI

struct PlaybackAppearanceTests {
  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_CAPTURE"] != nil))
  func captureSubtitlePanel() async throws {
    _ = NSApplication.shared
    let env = ProcessInfo.processInfo.environment
    let folder = URL(filePath: try #require(env["XVP_CAPTURE"]), directoryHint: .isDirectory)
    let session = Session(isPrivate: true)
    session.player.isMuted = true
    let host = PlayerWindowController(session: session)
    defer { host.discard() }
    session.open([URL(filePath: try #require(env["XVP_MOVIE"]))])
    let player = session.player
    // Let the first picture size the window before setting the widths under test.
    for _ in 0..<120 where !session.canSeek || !host.window.isVisible {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(session.canSeek && host.window.isVisible)
    player.pause()
    session.seek(to: 2, quietly: true)
    let start = "1\n00:00:00,000 --> 01:00:00,000\n"
    let primary = try await player.addSubtitles(
      Data((start + "The light is still on.\nWe can see it from here.\n\n").utf8),
      label: "", language: "en")
    let secondary = try await player.addSubtitles(
      Data((start + "لا يزال الضوء مضاءً.\n\n").utf8), label: "", language: "ar")
    session.choose(subtitles: primary, quietly: true)
    session.panel = .subtitles
    // Opening the panel applies the film’s minimum window size on the next turn.
    try await Task.sleep(for: .milliseconds(450))
    for width: CGFloat in [604, 615, 616, 617] {
      host.window.setContentSize(CGSize(width: width, height: 340))
      player.secondarySubtitleTrack = width == 604 ? nil : secondary
      session.chrome.hold(.keyboard, true)
      try await Task.sleep(for: .milliseconds(600))
      try #require(host.window.contentView?.bounds.width == width)
      let name = "Subtitles-\(Int(width))"
      try await capture(host.window, name: name, in: folder)
      session.showsStatistics = true
      try await Task.sleep(for: .milliseconds(200))
      try await capture(host.window, name: name + "-Statistics", in: folder)
      session.showsStatistics = false
      session.chrome.hold(.keyboard, false)
      session.chrome.hide()
      try await Task.sleep(for: .milliseconds(500))
      try await capture(host.window, name: name + "-Hidden", in: folder)
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_CAPTURE"] != nil))
  func capturePlayback() async throws {
    _ = NSApplication.shared
    let env = ProcessInfo.processInfo.environment
    let folder = URL(filePath: try #require(env["XVP_CAPTURE"]), directoryHint: .isDirectory)
    let video = URL(filePath: try #require(env["XVP_MOVIE"]))
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let settings = Preferences(store: defaults)
    settings.addsNeighbors = false
    let session = Session(preferences: settings, isPrivate: true)
    session.player.isMuted = true
    let host = PlayerWindowController(session: session)
    defer { host.discard() }
    session.open([video])
    host.bringToFront()
    session.chrome.hold(.keyboard, true)
    for _ in 0..<120 where !session.canSeek { try await Task.sleep(for: .milliseconds(50)) }
    try #require(session.canSeek)
    session.seek(to: (session.player.duration ?? 0) * 0.36, quietly: true)
    try await Task.sleep(for: .milliseconds(400))
    session.player.pause()
    let window = host.window
    for (name, width, appearance) in [
      ("Playback", 960, NSAppearance.Name.darkAqua), ("Compact", 384, .darkAqua),
      ("Daylight", 840, .aqua), ("Sidebar", 1056, .darkAqua), ("Bilingual", 1056, .darkAqua),
    ] {
      window.appearance = NSAppearance(named: appearance)
      window.setContentSize(NSSize(width: width, height: width * 9 / 16))
      window.center()
      if name == "Sidebar" {
        session.panel = .chapters
        try #require(!session.canMark)
        try await Task.sleep(for: .milliseconds(500))
        try await capture(window, name: "PrivateChapters", in: folder)
        session.panel = .subtitles
      }
      if name == "Bilingual" {
        let start = "1\n00:00:00,000 --> 01:00:00,000\n"
        let primary = try await session.player.addSubtitles(
          Data((start + "The light is still on.\n\n").utf8), label: "", language: "en")
        let secondary = try await session.player.addSubtitles(
          Data((start + "لا يزال الضوء مضاءً.\n\n").utf8), label: "", language: "ar")
        session.choose(subtitles: primary, quietly: true)
        session.player.secondarySubtitleTrack = secondary
      }
      session.chrome.show()
      try await Task.sleep(for: .milliseconds(700))
      try await capture(window, name: name, in: folder)
      let rect = try #require(session.controlsFrame)
      #expect(rect.minX >= 0 && rect.maxX <= CGFloat(width) + 1)
      if name == "Playback", let canvas = window.contentView, let frame = canvas.superview {
        let guide = NSHostingView(rootView: DropGuide(intent: .captions, hasFilm: true))
        guide.sizingOptions = []
        guide.safeAreaRegions = []
        guide.frame = canvas.frame
        frame.addSubview(guide, positioned: .above, relativeTo: canvas)
        defer { guide.removeFromSuperview() }
        try await Task.sleep(for: .milliseconds(700))
        try await capture(window, name: "Drop", in: folder)
      }
    }
    host.window.orderOut(nil)
    try await captureWelcome(in: folder)
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_CAPTURE"] != nil))
  func capturePanes() async throws {
    _ = NSApplication.shared
    let env = ProcessInfo.processInfo.environment
    let folder = URL(filePath: try #require(env["XVP_CAPTURE"]), directoryHint: .isDirectory)
    let film = URL(filePath: try #require(env["XVP_MOVIE"]))
    let tracks = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Tracks.mkv").standardizedFileURL
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    let file = folder.appending(path: suite)
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: file)
    }
    let settings = Preferences(store: defaults)
    settings.remembersHistory = true
    settings.showsPosters = false
    settings.addsNeighbors = false
    let history = History(file: file)
    for (name, urls) in [("Single", [film]), ("Tracks", [tracks, film])] {
      let session = Session(preferences: settings, history: history)
      let host = PlayerWindowController(session: session)
      defer { host.discard() }
      session.player.isMuted = true
      session.chrome.hold(.keyboard, true)
      let window = host.window
      session.open(urls)
      host.bringToFront()
      // A seekable timeline may arrive before the chapter and track metadata.
      for _ in 0..<120 {
        if session.url == urls.first, session.canMark,
          name == "Single" || (!session.chapters.isEmpty && !session.player.audioTracks.isEmpty)
        {
          break
        }
        try await Task.sleep(for: .milliseconds(50))
      }
      try #require(session.url == urls.first)
      try #require(session.canSeek)
      try #require(session.canMark)
      session.player.pause()
      if name == "Tracks" {
        try #require(!session.chapters.isEmpty && !session.player.audioTracks.isEmpty)
        let url = try #require(session.url)
        history.addMarker("A very long bookmark name that needs space", at: 1, to: url)
        try #require(session.markers.count == 1)
      }
      try await Task.sleep(for: .milliseconds(450))
      for (suffix, size) in [
        ("", CGSize(width: 1040, height: 716)),
        ("Compact", CGSize(width: 520, height: 340)),
      ] {
        window.setContentSize(size)
        window.center()
        for panel in Session.Panel.allCases {
          session.panel = panel
          try await Task.sleep(for: .milliseconds(420))
          try await capture(window, name: name + panel.rawValue + suffix, in: folder)
          #expect(session.panel == panel)
          let rect = try #require(session.controlsFrame)
          #expect(window.contentView?.bounds.contains(rect) == true)
        }
      }
    }
  }

  private func captureWelcome(in folder: URL) async throws {
    let file = folder.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: file) }
    let history = History(file: file)
    let welcome = Windows.welcomeWindow(history: history)
    welcome.isReleasedWhenClosed = false
    defer { welcome.close() }
    welcome.center()
    welcome.makeKeyAndOrderFront(nil)
    for (name, look) in [("Welcome", NSAppearance.Name.aqua), ("Recents", .darkAqua)] {
      welcome.appearance = NSAppearance(named: look)
      if name == "Recents" {
        for (index, title) in ["Seasons", "جولة في المدينة", "The Lighthouse", "Mountain Pass"]
          .enumerated()
        {
          let url = URL(filePath: "/Movies/\(title).mov")
          history.open(url, title: title)
          history.keep(url, position: Double(index) * 314, duration: 1320)
        }
      }
      try await Task.sleep(for: .milliseconds(640))
      try await capture(welcome, name: name, in: folder)
    }
  }

}

func capture(_ window: NSWindow, name: String, in folder: URL) async throws {
  let content = try await SCShareableContent.excludingDesktopWindows(
    true, onScreenWindowsOnly: true)
  let own = try #require(
    content.windows.first {
      $0.windowID == window.windowNumber && $0.owningApplication?.processID == getpid()
    })
  try await capture(own, name: name, in: folder)
}

func capture(_ own: SCWindow, name: String, in folder: URL) async throws {
  let config = SCStreamConfiguration()
  config.width = Int(own.frame.width * 2)
  config.height = Int(own.frame.height * 2)
  config.ignoreShadowsSingleWindow = true
  config.showsCursor = false
  let image = try await SCScreenshotManager.captureImage(
    contentFilter: SCContentFilter(desktopIndependentWindow: own), configuration: config)
  let data = try #require(
    NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]))
  try data.write(to: folder.appending(path: name + ".png"))
}
