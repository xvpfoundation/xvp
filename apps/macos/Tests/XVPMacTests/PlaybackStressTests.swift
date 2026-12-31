import AVFoundation
import AppKit
import ScreenCaptureKit
import SwiftUI
import Testing

@testable import MacUI

/// Run with a newline-separated list of local, seekable movies longer than 15 seconds.
@Suite(.serialized, .enabled(if: ProcessInfo.processInfo.environment["XVP_STRESS_FILES"] != nil))
struct PlaybackStressTests {
  @Test func pictureInPictureReturnStaysReachable() async throws {
    try await exercise { session, host in
      session.chrome.hold(.keyboard, true)
      let canvas = NSHostingView(
        rootView: PlayerScreen(session: session).environment(\.accessibilityEnabled, true))
      canvas.sizingOptions = []
      host.window.contentView = canvas
      let player = session.player
      let captions = try await player.addSubtitles(
        Data("1\n00:00:00,000 --> 01:00:00,000\nHello.\nA second line.\n\n".utf8),
        label: "", language: "en")
      session.choose(subtitles: captions, quietly: true)
      let pip = player.pictureInPicture
      for _ in 0..<100 where !pip.isPossible { try await Task.sleep(for: .milliseconds(50)) }
      try #require(pip.isPossible)
      pip.start()
      defer { pip.stop() }
      try await Task.sleep(for: .seconds(1))
      try #require(pip.isActive)
      for (width, height) in [
        (340, 192), (604, 340), (615, 346), (616, 346), (960, 540), (360, 640),
      ] {
        if width == 360 {
          session.turn(clockwise: true)
          try await Task.sleep(for: .milliseconds(500))
        }
        session.panel = width > 340 ? .audio : nil
        host.window.setContentSize(CGSize(width: width, height: height))
        host.window.center()
        for y in [0.0, 0.5, 1.0] {
          session.preferences.controllerPlace = CGPoint(x: 0.5, y: y)
          try await Task.sleep(for: .milliseconds(400))
          if let folder = ProcessInfo.processInfo.environment["XVP_CAPTURE"] {
            try await capture(
              host.window, name: "Return-\(width)-\(Int(2*y))", in: URL(filePath: folder))
          }
          let elements = (canvas.accessibilityChildren() ?? []).map { $0 as AnyObject }
          let controls = try #require(
            elements.first {
              $0.accessibilityLabel?() == String(localized: .macControls)
            }?.accessibilityFrame?())
          let button = try #require(
            elements.first {
              $0.accessibilityLabel?() == String(localized: .macReturnToWindow)
            }?.accessibilityFrame?())
          #expect(host.window.frame.contains(button))
          #expect(button.maxY <= host.window.frame.maxY - host.window.titleBarHeight)
          #expect(!button.intersects(controls))
          if let picker = elements.first(where: { $0.accessibilityRole?() == .radioGroup })?
            .accessibilityFrame?()
          {
            if width == 360 {
              #expect(button.minY > picker.maxY)
            } else {
              #expect(button.maxX < picker.minX || button.minX > picker.maxX)
            }
          }
        }
      }
    }
  }

  @Test func resumeActionAvoidsMovedControls() async throws {
    try await exercise { session, host in
      session.player.pause()
      session.chrome.hold(.keyboard, true)
      let canvas = NSHostingView(
        rootView: PlayerScreen(session: session).environment(\.accessibilityEnabled, true))
      canvas.sizingOptions = []
      host.window.contentView = canvas
      host.window.setContentSize(WindowGeometry.least)
      session.resumedAt = 3661
      for y in [0.0, 0.5, 1.0] {
        session.preferences.controllerPlace = CGPoint(x: 0.5, y: y)
        try await Task.sleep(for: .milliseconds(340))
        let elements = (canvas.accessibilityChildren() ?? []).map { $0 as AnyObject }
        let controls = try #require(
          elements.first {
            $0.accessibilityLabel?() == String(localized: .macControls)
          }?.accessibilityFrame?())
        let button = try #require(
          elements.first {
            $0.accessibilityLabel?() == String(localized: .macStartFromBeginning)
          }?.accessibilityFrame?())
        #expect(host.window.frame.contains(button))
        #expect(!button.intersects(controls))
      }
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MUSIC"] != nil))
  func leavingFullScreenWithMusicAndAnOpenPanel() async throws {
    let music = URL(filePath: try #require(ProcessInfo.processInfo.environment["XVP_MUSIC"]))
    try await exercise { session, host in
      let window = host.window
      let entering = Notification(name: NSWindow.willEnterFullScreenNotification, object: window)
      let leaving = Notification(name: NSWindow.didExitFullScreenNotification, object: window)
      host.windowWillEnterFullScreen(entering)
      session.open([music])
      try await ready(session, music)
      host.windowDidExitFullScreen(leaving)
      try await Task.sleep(for: .milliseconds(500))
      #expect(window.frame.size == PlayerWindowController.musicSize)
      session.panel = .audio
      let canvas = NSHostingView(
        rootView: PlayerScreen(session: session).environment(\.accessibilityEnabled, true))
      canvas.sizingOptions = []
      window.contentView = canvas
      let title = session.player.info.title ?? session.title
      for width in [616, 730, 960] {
        let size = CGSize(width: width, height: 420)
        window.setContentSize(size)
        window.center()
        try await Task.sleep(for: .milliseconds(420))
        let elements = (canvas.accessibilityChildren() ?? []).map { $0 as AnyObject }
        let details = try #require(
          elements.first {
            let label: String? = $0.accessibilityLabel?()
            let value: String? = $0.accessibilityValue?()
            return label?.contains(title) == true || value?.contains(title) == true
          }?.accessibilityFrame?())
        let controls = try #require(
          elements.first {
            $0.accessibilityLabel?() == String(localized: .macControls)
          }?.accessibilityFrame?())
        #expect(abs(controls.midX - details.midX) < 2)
        #expect(!controls.intersects(details))
        host.windowWillEnterFullScreen(entering)
        host.windowDidExitFullScreen(leaving)
        #expect(window.frame.size == size)
      }
    }
  }

  @Test func fitAndRotateKeepTheWindowOnScreen() async throws {
    try await exercise { session, host in
      session.chrome.hold(.keyboard, true)
      let window = host.window
      for movie in movies {
        if session.url != movie {
          session.open([movie])
          try await ready(session, movie)
        }
        session.player.pause()
        for turn in 0..<4 {
          if turn != 0 { session.turn(clockwise: true) }
          session.panel = turn.isMultiple(of: 2) ? nil : .video
          try await Task.sleep(for: .milliseconds(420))
          host.resize(to: .fit)
          try await Task.sleep(for: .milliseconds(360))
          let screen = try #require(window.screen?.visibleFrame)
          #expect(screen.contains(window.frame))
          let controls = try #require(session.controlsFrame)
          #expect(window.contentView?.bounds.contains(controls) == true)
          #expect(window.frame.width >= WindowGeometry.least.width)
          #expect(window.frame.height >= WindowGeometry.least.height)
        }
      }
    }
  }

  @Test func playbackFactsStayClearOfMovedControls() async throws {
    try await exercise { session, host in
      session.chrome.hold(.keyboard, true)
      session.player.pause()
      session.showsStatistics = true
      let movie = try #require(session.player.pictureSize)
      let label = String(
        localized: .macPixelDimensions(
          Int(movie.width).formatted(.number.grouping(.never)),
          Int(movie.height).formatted(.number.grouping(.never))))
      let window = host.window
      let canvas = NSHostingView(
        rootView: PlayerScreen(session: session).environment(\.accessibilityEnabled, true))
      canvas.sizingOptions = []
      window.contentView = canvas
      for (width, height) in [(384, 216), (340, 192), (640, 360)] {
        for y in [0.0, 1.0] {
          window.setContentSize(NSSize(width: width, height: height))
          session.preferences.controllerPlace = CGPoint(x: 0.5, y: y)
          try await Task.sleep(for: .milliseconds(520))
          if let folder = ProcessInfo.processInfo.environment["XVP_CAPTURE"] {
            try await capture(window, name: "Facts-\(width)-\(Int(y))", in: URL(filePath: folder))
          }
          let children = (canvas.accessibilityChildren() ?? []).map { $0 as AnyObject }
          let controls = try #require(
            children.first {
              $0.accessibilityLabel?() == String(localized: .macControls)
            }?.accessibilityFrame?())
          let card = try #require(
            children.first {
              let value: String? = $0.accessibilityValue?()
              return value?.contains(label) == true
            }?.accessibilityFrame?())
          #expect(!card.intersects(controls))
          #expect(window.frame.contains(card))
        }
      }
    }
  }

  @Test func endOfItemWinsOverRepeatingAndAutoplayInItsWindow() async throws {
    try await exercise { session, _ in
      let movie = movies[0]
      let other = Session(preferences: session.preferences, isPrivate: true)
      other.player.isMuted = true
      defer { other.close() }
      other.open([movie])
      try await ready(other, movie)
      session.preferences.playsNext = true
      session.append([movies.last ?? movie])
      for _ in 0..<100 where session.queue.items.count < 2 {
        try await Task.sleep(for: .milliseconds(20))
      }
      try #require(session.queue.items.count == 2 && session.queue.advancesAutomatically)
      session.markLoop()
      try #require(session.loopStart != nil)
      session.queue.repetition = .one
      session.setSleep(.item)
      #expect(session.loopStart == nil)
      #expect(session.queue.repetition == .off)
      session.cycleRepetition()
      session.cycleRepetition()
      #expect(session.queue.repetition != .one)
      session.markLoop()
      #expect(session.loopStart == nil)
      let end = try #require(session.player.duration)
      session.seek(to: end - 1)
      try await Task.sleep(for: .seconds(2))
      #expect(session.queue.currentIndex == 0)
      #expect(!session.isPlaying && session.sleep == nil)
      #expect(other.isPlaying)
      other.setSleep(.after(900))
      other.close()
      #expect(other.sleep == nil)
    }
  }

  @Test func frameDisplayFollowsSteppingAndResetsBetweenFilms() async throws {
    try await exercise { session, host in
      session.player.pause()
      session.chrome.hold(.keyboard, true)
      host.window.setContentSize(CGSize(width: 340, height: 210))
      for _ in 0..<100 where session.frameIndex == nil {
        try await Task.sleep(for: .milliseconds(30))
      }
      let frames = try #require(session.frameIndex)
      let preference = session.preferences.showsRemaining
      for _ in 0..<40 {
        session.showsFrames.toggle()
        try await Task.sleep(for: .milliseconds(12))
      }
      session.showsFrames = true
      let start = try #require(await frames.number(at: session.player.currentTime))
      let next = try #require(try await session.player.step(.forward))
      #expect(await frames.number(at: next) == start + 1)
      #expect(!session.isPlaying && session.preferences.showsRemaining == preference)
      let controls = try #require(session.controlsFrame)
      #expect(host.window.contentView?.bounds.contains(controls) == true)
      session.open([movies.last ?? movies[0]])
      try await ready(session, movies.last ?? movies[0])
      #expect(!session.showsFrames)
    }
  }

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

  @Test func oneDragHasOneWayBack() async throws {
    try await exercise { session, _ in
      session.player.pause()
      session.scrubbing.begin()
      let origin = try #require(session.scrubbing.origin)
      for time in 2...12 { session.scrubbing.move(to: Double(time)) }
      session.scrubbing.end()
      try await Task.sleep(for: .milliseconds(400))
      #expect(session.scrubbing.previous == origin)
      session.goBack()
      try await Task.sleep(for: .milliseconds(400))
      #expect(abs(session.player.currentTime - origin) < 0.3)
      #expect(!session.isPlaying)
      #expect(session.scrubbing.previous == nil)
      session.seek(to: 7)
      #expect(session.canGoBack)
    }
  }

  @Test func findingLinesRepeatedlyKeepsTheMoviePaused() async throws {
    try await exercise { session, host in
      session.player.pause()
      let track = try await session.player.addSubtitles(
        Data("1\n00:00:00,000 --> 00:01:00,000\nHello\n\n".utf8), label: "English")
      session.choose(subtitles: track, quietly: true)
      host.window.setContentSize(CGSize(width: 616, height: 350))
      for _ in 0..<4 {
        session.panel = .subtitles
        session.wantsLineSearch = true
        try await Task.sleep(for: .milliseconds(500))
        try #require(host.window.firstResponder is NSTextView)
        #expect(!session.isPlaying)
        session.panel = nil
        try await Task.sleep(for: .milliseconds(400))
      }
    }
  }

  @Test func switchingTracksKeepsTheirTimingPrivate() async throws {
    try await exercise { session, _ in
      let player = session.player
      let data = Data("1\n00:00:00,000 --> 00:01:00,000\nHello\n\n".utf8)
      let english = try await player.addSubtitles(data, label: "English")
      let arabic = try await player.addSubtitles(data, label: "Arabic")
      for i in 0..<40 {
        session.choose(subtitles: english, quietly: true)
        try await Task.sleep(for: .milliseconds(16))
        if i > 0 { try #require(player.subtitleDelay == 0.3) }
        session.setDelay(0.3)
        session.choose(subtitles: arabic, quietly: true)
        try await Task.sleep(for: .milliseconds(16))
        if i > 0 { try #require(player.subtitleDelay == -0.5) }
        session.setDelay(-0.5)
      }
      #expect(!session.mayRemember)
    }
  }

  @Test func sleepTimerHonorsItsLastSetting() async throws {
    try await exercise { session, _ in
      for _ in 0..<100 {
        session.setSleep(.after(0.1))
        session.setSleep(nil)
      }
      try await Task.sleep(for: .milliseconds(300))
      #expect(session.isPlaying)
      #expect(session.secondsUntilSleep == nil)
      session.setSleep(.after(900))
      #expect(session.canRepeatItem)
      let remaining = try #require(session.secondsUntilSleep)
      #expect((899...900).contains(remaining))
      session.setSleep(.item)
      try await Task.sleep(for: .milliseconds(60))
      #expect(!session.queue.advancesAutomatically)
      let itemLeft = try #require(session.secondsUntilSleep)
      #expect(itemLeft > 0 && itemLeft <= (session.player.duration ?? 0))
      session.setSleep(.after(0.2))
      try await Task.sleep(for: .milliseconds(500))
      #expect(!session.isPlaying && session.sleep == nil)
      session.player.play()
      session.setSleep(.chapter(session.player.currentTime + 0.3))
      #expect(!session.canRepeatItem)
      try await Task.sleep(for: .milliseconds(900))
      #expect(!session.isPlaying && session.sleep == nil)
      #expect(session.canRepeatItem)
    }
  }

  @Test func playbackFactsDoNotResizeTheMovie() async throws {
    try await exercise { session, host in
      let size = host.window.frame.size
      for _ in 0..<20 {
        session.showsStatistics = true
        try await Task.sleep(for: .milliseconds(50))
        session.showsStatistics = false
        try await Task.sleep(for: .milliseconds(30))
        #expect(host.window.frame.size == size)
      }
      #expect(session.isPlaying)
      #expect(session.monitor.numbers == nil)
    }
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MUSIC"] != nil))
  func movingBetweenTheMiniPlayerAndVideo() async throws {
    let music = URL(filePath: try #require(ProcessInfo.processInfo.environment["XVP_MUSIC"]))
    try await exercise { session, host in
      session.open([music])
      try await ready(session, music)
      try await Task.sleep(for: .milliseconds(500))
      let content = try #require(host.window.contentView)
      let button = NSPoint(x: content.bounds.maxX - 24, y: content.bounds.maxY - 48)
      let hit = try #require(content.hitTest(button))
      let intercepted = hit is StageView
      #expect(!intercepted)
      let size = host.window.frame.size
      let item = session.queue.currentItem?.id
      for _ in 0..<20 {
        host.toggleMiniPlayer()
        #expect(session.isMiniPlayer && host.window.level == .floating)
        #expect(host.window.frame.size == MiniPlayer.size)
        #expect(session.menuBarTitle == String(localized: .macPrivateWindow))
        host.toggleMiniPlayer()
        #expect(!session.isMiniPlayer && host.window.level == .normal)
        #expect(host.window.frame.size == size)
        #expect(session.queue.currentItem?.id == item && session.isPlaying)
      }
      session.scrubbing.move(to: 3)
      try #require(session.scrubbing.isActive && !session.player.isPlaying)
      host.toggleMiniPlayer()
      #expect(!session.scrubbing.isActive && session.player.isPlaying)
      let mini = host.window.frame
      host.resize(to: .larger)
      try await Task.sleep(for: .milliseconds(400))
      #expect(host.window.frame == mini)
      if let folder = ProcessInfo.processInfo.environment["XVP_CAPTURE"] {
        try await capture(host.window, name: "Mini", in: URL(filePath: folder))
      }
      session.scrubbing.move(to: 6)
      try #require(session.scrubbing.isActive && !session.player.isPlaying)
      host.toggleMiniPlayer()
      #expect(!session.scrubbing.isActive && session.player.isPlaying)
      session.player.pause()
      session.scrubbing.move(to: 4)
      host.toggleMiniPlayer()
      #expect(!session.scrubbing.isActive && !session.player.isPlaying)
      session.open([movies[0]])
      try await ready(session, movies[0])
      #expect(!session.isMiniPlayer)
      #expect(host.window.level == .normal)
    }
  }

  @Test func holdingTwoFingersAtTheStartSeeksOnlyOnce() async throws {
    try await exercise { session, _ in
      session.preferences.givesTaps = false
      let stage = StageView(session: session)
      @MainActor func scroll(_ phase: CGScrollPhase, _ points: Int32) throws {
        let event = try #require(
          CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
            wheel1: 0, wheel2: points, wheel3: 0))
        event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(phase.rawValue))
        stage.scrollWheel(with: try #require(NSEvent(cgEvent: event)))
      }

      let events = session.player.events
      var seeks: [Double] = []
      let observer = Task { @MainActor in
        for await event in events {
          if case .seeked(let time) = event { seeks.append(time) }
        }
      }
      defer { observer.cancel() }

      try scroll(.began, 500)
      for _ in 0..<100 where seeks.isEmpty { try await Task.sleep(for: .milliseconds(20)) }
      try #require(seeks == [0])
      for _ in 0..<24 {
        try scroll(.changed, 8)
        try await Task.sleep(for: .milliseconds(16))
      }
      try scroll(.ended, 0)
      try await Task.sleep(for: .milliseconds(250))
      #expect(seeks == [0])
      #expect(!session.scrubbing.isActive && session.player.isPlaying)
    }
  }

  @Test func quickScrubbingLimitsPreviewsButFinishesAtTheLastPoint() async throws {
    try await exercise { session, _ in
      let player = session.player
      player.pause()
      let events = player.events
      var seeks = 0
      let observer = Task { @MainActor in
        for await event in events {
          if case .seeked = event { seeks += 1 }
        }
      }
      defer { observer.cancel() }

      let start = ContinuousClock.now
      for index in 0..<72 {
        session.scrubbing.move(to: Double((index * 7) % 12))
        try await Task.sleep(for: .milliseconds(8))
      }
      let elapsed = ContinuousClock.now - start
      #expect(Duration.seconds(Double(max(0, seeks - 1)) / 30) <= elapsed)
      session.scrubbing.move(to: 13)
      session.scrubbing.end()
      #expect(player.currentTime == 13)
      for _ in 0..<100 where player.seekTarget != nil {
        try await Task.sleep(for: .milliseconds(20))
      }
      #expect(player.seekTarget == nil && !player.isPlaying)
      #expect(abs(player.currentTime - 13) < 0.1)
    }
  }

  @Test func togglingPlaybackWhileScrubbingTakesEffectOnRelease() async throws {
    try await exercise { session, _ in
      for playing in [true, false] {
        try #require(session.isPlaying == playing)
        session.scrubbing.move(to: 4)
        session.perform(.togglePlayback)
        #expect(session.isPlaying != playing)
        #expect(!session.player.isPlaying)
        session.scrubbing.move(to: 6)
        session.scrubbing.end()
        #expect(session.player.isPlaying != playing)
      }
    }
  }

  @Test func interruptedDragsDoNotRestartPlayback() async throws {
    try await exercise { session, host in
      session.scrubbing.move(to: 3)
      session.pauseUnwatched()
      #expect(!session.scrubbing.isActive)
      session.scrubbing.end()
      #expect(!session.isPlaying)

      session.preferences.pausesInDock = true
      session.player.play()
      session.scrubbing.move(to: 4)
      let window = host.window
      host.windowDidMiniaturize(
        Notification(name: NSWindow.didMiniaturizeNotification, object: window))
      #expect(!session.scrubbing.isActive)
      session.scrubbing.end()
      #expect(!session.isPlaying)
      host.windowDidDeminiaturize(
        Notification(name: NSWindow.didDeminiaturizeNotification, object: window))
      #expect(session.isPlaying)

      session.preferences.pausesUnwatched = false
      session.scrubbing.move(to: 5)
      session.pauseUnwatched()
      #expect(!session.scrubbing.isActive && session.isPlaying)
      session.scrubbing.move(to: 6)
      session.close()
      #expect(!session.scrubbing.isActive && !session.isPlaying)
    }
  }

  @Test func aSleepTimerThatFiredInTheDockKeepsTheMoviePaused() async throws {
    try await exercise { session, host in
      session.preferences.pausesInDock = true
      session.setSleep(.after(0.2))
      session.scrubbing.move(to: 4)
      host.windowDidMiniaturize(
        Notification(name: NSWindow.didMiniaturizeNotification, object: host.window))
      try #require(!session.isPlaying)
      for _ in 0..<100 where session.sleep != nil {
        try await Task.sleep(for: .milliseconds(20))
      }
      try #require(session.sleep == nil)
      host.windowDidDeminiaturize(
        Notification(name: NSWindow.didDeminiaturizeNotification, object: host.window))
      #expect(!session.isPlaying)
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
