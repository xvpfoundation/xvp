import AppKit
import SwiftUI
import Testing
import XVP

@testable import MacUI

@Suite(.serialized) struct SidebarTests {

  @Test(arguments: [LayoutDirection.leftToRight, .rightToLeft])
  func miniPlayerKeepsPlaybackButtonsInOrder(_ direction: LayoutDirection) async throws {
    _ = NSApplication.shared
    let session = Session(isPrivate: true)
    defer { session.close() }
    session.isMiniPlayer = true
    let view = MiniPlayer(session: session)
      .environment(\.layoutDirection, direction)
      .environment(\.accessibilityEnabled, true)
    let host = NSHostingView(rootView: view)
    let panel = panel(host, width: MiniPlayer.size.width, height: MiniPlayer.size.height)
    defer { panel.close() }
    try await Task.sleep(for: .milliseconds(50))
    host.layoutSubtreeIfNeeded()
    let elements = (host.accessibilityChildren() ?? []).map { $0 as AnyObject }
    func frame(_ title: LocalizedStringResource) throws -> CGRect {
      let label = String(localized: title)
      let button = try #require(elements.first { $0.accessibilityLabel?() == label })
      return try #require(button.accessibilityFrame?())
    }
    let previous = try frame(.macPrevious)
    let play = try frame(.macPlay)
    let next = try frame(.macNext)
    #expect(previous.maxX <= play.minX && play.maxX <= next.minX)
    #expect(abs(play.midX - (previous.midX + next.midX) / 2) <= 1)
    #expect(play.width > previous.width && previous.width == next.width)
    #expect(play.midY == previous.midY && play.midY == next.midY)
    for box in [previous, play, next, try frame(.macMute), try frame(.macReturnToWindow)] {
      #expect(panel.frame.contains(box))
      #expect(box.width >= 24 && box.height >= 24)
    }
  }

  @Test func welcomeCanFillWideAndPortraitDisplays() throws {
    _ = NSApplication.shared
    let history = History(file: URL.temporaryDirectory.appending(path: UUID().uuidString))
    let window = Windows.welcomeWindow(history: history)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let content = try #require(window.contentView?.subviews.first)
    for (width, height) in [(3440, 1440), (900, 1600), (512, 820), (360, 380), (764, 412)] {
      let size = CGSize(width: width, height: height)
      #expect(window.contentMaxSize.width >= size.width)
      #expect(window.contentMaxSize.height >= size.height)
      #expect(window.contentMinSize.width <= size.width)
      window.setContentSize(size)
      window.layoutIfNeeded()
      #expect(content.bounds.size == size)
    }
  }

  @Test func privatePlaybackExplainsWhatStaysOutOfHistory() async throws {
    _ = NSApplication.shared
    let session = Session(isPrivate: true)
    defer { session.close() }
    session.player.isMuted = true
    let film = URL(filePath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../samples/night-signal.mp4").standardizedFileURL
    try await session.player.open(film)
    for width: CGFloat in [300, 552] {
      let host = NSHostingView(
        rootView: ControllerView(session: session, width: width)
          .environment(\.accessibilityEnabled, true))
      let panel = panel(host, width: width, height: 118)
      defer { panel.close() }
      let controls = try #require(host.accessibilityChildren()?.first) as AnyObject
      let items = (controls.accessibilityChildren?() ?? []).map { $0 as AnyObject }
      let title = String(localized: .macPrivateWindow)
      let indicators = items.filter { item in
        if item.accessibilityRole?() == .staticText {
          let value: String? = item.accessibilityValue?()
          return value == title
        }
        return item.accessibilityLabel?() == title
      }
      try #require(indicators.count == 1)
      #expect(indicators[0].accessibilityHelp?() == String(localized: .macPrivateWindowHelp))
    }
  }

  @Test func forwardPressureButtonKeepsTheRoundSkipTarget() throws {
    _ = NSApplication.shared
    let session = Session(isPrivate: true)
    defer { session.close() }
    let host = NSHostingView(rootView: ForwardButton(session: session))
    let panel = panel(host, width: 32, height: 32)
    defer { panel.close() }
    @MainActor func button(in view: NSView) -> NSButton? {
      if let button = view as? NSButton { return button }
      return view.subviews.lazy.compactMap { button(in: $0) }.first
    }
    let control = try #require(button(in: host))
    let frame = control.frame
    #expect(frame.size == CGSize(width: 32, height: 32))
    #expect(control.hitTest(CGPoint(x: frame.midX, y: frame.midY)) === control)
    #expect(control.hitTest(CGPoint(x: frame.minX + 1, y: frame.minY + 1)) == nil)
  }

  @Test func playerMenuShowsSymbolsForCommonActions() throws {
    _ = NSApplication.shared
    let session = Session(isPrivate: true)
    defer { session.close() }
    let menu = NSHostingMenu(rootView: ContextMenu(session: session))
    menu.update()
    for title in [
      String(localized: .macPlay), String(localized: .macSubtitles),
      String(localized: .macPlaybackSpeed), String(localized: .macEnterFullScreen),
    ] {
      let item = try #require(menu.item(withTitle: title))
      #expect(item.image != nil)
    }
  }

  @Test func miniPlayerHelpFollowsShortcutChanges() async throws {
    _ = NSApplication.shared
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    let session = Session(preferences: settings, isPrivate: true)
    defer { session.close() }
    let controls = VStack {
      MiniPlayer(session: session)
      PictureInPictureButton(session: session)
    }
    let host = NSHostingView(rootView: controls.environment(\.accessibilityEnabled, true))
    let panel = panel(host, width: 380, height: 140)
    defer { panel.close() }
    for key in ["k", "⌥s", "⌃⇧r"] {
      let assigned = settings.keys.assign(key, to: .play)
      try #require(assigned)
      try await Task.sleep(for: .milliseconds(50))
      host.layoutSubtreeIfNeeded()
      let elements = (host.accessibilityChildren() ?? []).map { $0 as AnyObject }
      for (label, shortcut) in [
        (String(localized: .macPlay), key.uppercased()),
        (String(localized: .macNext), "⌘→"),
        (String(localized: .macPictureInPicture), "⌃⌘P"),
      ] {
        let button = try #require(elements.first { $0.accessibilityLabel?() == label })
        let help = button.accessibilityHelp?() ?? ""
        #expect(help.contains(shortcut))
      }
    }
  }

  private func panel(_ host: NSView, width: CGFloat, height: CGFloat) -> NSPanel {
    let panel = NSPanel(
      contentRect: NSRect(x: 0, y: 0, width: width, height: height),
      styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    panel.isReleasedWhenClosed = false
    panel.contentView = host
    host.layoutSubtreeIfNeeded()
    return panel
  }

  @Test(arguments: [true, false], [0.0, 15.0])
  func startOverIsOnlyOfferedWhenThereIsAChoice(_ resumes: Bool, _ position: Double) throws {
    _ = NSApplication.shared
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    settings.resumes = resumes
    let history = History(file: .temporaryDirectory.appending(path: name))
    let url = try #require(URL(string: "https://example.org/film.mp4"))
    let entry = History.Entry(url: url, title: name, position: position, duration: 60, date: .now)
    let row = WelcomeView(history: history, preferences: settings).recentRow(entry)
    let host = NSHostingView(rootView: row.environment(\.accessibilityEnabled, true))
    let panel = panel(host, width: 360, height: 56)
    defer { panel.close() }
    let actions = (host.accessibilityChildren() ?? []).flatMap { item in
      ((item as AnyObject).accessibilityCustomActions?() ?? []).map(\.name)
    }
    #expect(actions.contains(String(localized: .macRemoveFromRecents)))
    #expect(actions.contains(String(localized: .macStartOver)) == (resumes && position > 0))
  }

  @Test(arguments: LoopEnd.allCases)
  func eachLoopHandleExposesTenthsToVoiceOver(_ end: LoopEnd) throws {
    _ = NSApplication.shared
    let loop = 11.9...24.1
    let control = LoopHandle(end: end, loop: loop, range: 0...60, width: 320, notices: Notices()) {
      _ in
    }
    let host = NSHostingView(rootView: control.environment(\.accessibilityEnabled, true))
    let panel = panel(host, width: 320, height: 24)
    defer { panel.close() }
    let label = String(localized: end == .start ? .macSetLoopStart : .macSetLoopEnd)
    let slider = try #require(
      (host.accessibilityChildren() ?? []).map { $0 as AnyObject }.first {
        $0.accessibilityLabel?() == label
      })
    #expect(slider.accessibilityRole?() == .slider)
    let time = Duration.seconds(end.time(in: loop))
    let spoken = time.formatted(
      .units(allowed: [.seconds], width: .wide, fractionalPart: .show(length: 1)))
    #expect(slider.accessibilityValueDescription?() == spoken)
  }

  @Test(arguments: LayoutDirection.allCases)
  func eachGraphReadsItsPeakOnce(_ direction: LayoutDirection) throws {
    _ = NSApplication.shared
    let grid = Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 8, verticalSpacing: 5)
    {
      Text(.macLastMinute)
      Trace(name: .macLoadedAhead, values: [nil, 12, 30, nil, 7], seconds: true)
    }
    let section = DisclosureGroup(isExpanded: .constant(true)) {
      grid
    } label: {
      Text(.macPlayback)
    }
    let host = NSHostingView(
      rootView: section.font(.subheadline)
        .environment(\.accessibilityEnabled, true)
        .environment(\.layoutDirection, direction))
    let panel = panel(host, width: 262, height: 100)
    defer { panel.close() }
    let label = String(localized: .macLoadedAhead)
    let rows = (host.accessibilityChildren() ?? []).map { $0 as AnyObject }.filter {
      $0.accessibilityLabel?() == label
    }
    #expect(rows.count == 1)
    let row = try #require(rows.first)
    try #require(row.accessibilityRole?() == .staticText)
    let peak = String(localized: .macPeak(Timecode.spoken(30)))
    let value: String? = row.accessibilityValue?()
    #expect(value == peak)
  }

  @Test func findFollowsTheKeyWindow() throws {
    _ = NSApplication.shared
    let windows = Windows()
    let movie = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 400, height: 300),
      styleMask: [.titled], backing: .buffered, defer: false)
    movie.isReleasedWhenClosed = false
    defer {
      windows.close(.welcome)
      movie.close()
    }
    movie.makeKeyAndOrderFront(nil)
    // The test runner can be a background process. Drive the same notifications AppKit sends.
    let center = NotificationCenter.default
    let before = Set(NSApp.windows)
    windows.show(.welcome)
    let welcome = try #require(NSApp.windows.first { !before.contains($0) && $0.isVisible })
    center.post(name: NSWindow.didBecomeKeyNotification, object: movie)
    try #require(windows.keyWindow === movie)
    for _ in 0..<8 {
      windows.show(.welcome)
      center.post(name: NSWindow.didBecomeKeyNotification, object: welcome)
      center.post(name: NSWindow.didResignKeyNotification, object: movie)
      #expect(windows.welcomeIsKey)
      #expect(windows.keyWindow !== movie)
      movie.makeKeyAndOrderFront(nil)
      center.post(name: NSWindow.didResignKeyNotification, object: welcome)
      center.post(name: NSWindow.didBecomeKeyNotification, object: movie)
      #expect(!windows.welcomeIsKey)
      #expect(windows.keyWindow === movie)
    }
  }

  @Test(arguments: LayoutDirection.allCases)
  func longTitlesStayInsideTheMusicPlayer(_ direction: LayoutDirection) {
    _ = NSApplication.shared
    for text in [
      "XVP", String(repeating: "A long track title ", count: 15),
      String(repeating: "موسيقى مسائية ", count: 20),
    ] {
      for width: CGFloat in [90, 130, 180, 246, 400] {
        let title = MusicTitle(text: text)
          .font(.headline).frame(width: width)
          .environment(\.layoutDirection, direction)
        let size = NSHostingView(rootView: title).fittingSize
        let single = NSHostingView(rootView: Text("XVP").font(.headline)).fittingSize
        #expect(size.width == width && size.height > 0 && size.height < single.height * 2)
      }
    }
    #expect(MusicTitle.distance(text: 220, available: 240) == 0)
    #expect(MusicTitle.distance(text: 280, available: 240) == 40)
    #expect(MusicTitle.distance(text: 280, available: 0) == 0)
  }

  @Test(arguments: LayoutDirection.allCases)
  func largePanelLabelsCanUseTheWholeRow(_ direction: LayoutDirection) {
    _ = NSApplication.shared
    let title = String(localized: .macUseTheCaptionStyleOfTheMac)
    let label = Text(title).font(.title2).fixedSize(horizontal: false, vertical: true)
    let control = Toggle(title, isOn: .constant(true)).toggleStyle(.switch).frame(width: 142)
    let stacked = VStack(alignment: .leading, spacing: 8) {
      label
      control.labelsHidden()
    }
    let row = PanelRow(title: title) { control }.font(.title2)
    for width: CGFloat in [210, 232, 260] {
      let reference = NSHostingView(rootView: stacked.frame(width: width)).fittingSize
      let measured = NSHostingView(
        rootView: row.frame(width: width)
          .environment(\.layoutDirection, direction)
      ).fittingSize
      #expect(measured.height <= reference.height)
    }
  }

  @Test func assistiveNavigationKeepsTheControlsAvailable() async throws {
    let chrome = Chrome(time: .milliseconds(5))
    for _ in 0..<20 {
      chrome.hold(.voiceOver, true)
      chrome.hold(.keyboard, true)
      chrome.hold(.voiceOver, false)
      chrome.hide()
      #expect(chrome.isVisible)
      chrome.hold(.keyboard, false)
      chrome.hold(.voiceOver, true)
      try await Task.sleep(for: .milliseconds(12))
      #expect(chrome.isVisible)
      chrome.hold(.voiceOver, false)
      chrome.hide()
      #expect(!chrome.isVisible)
    }
  }

  @Test func subtitlePreviewFitsDifferentStyles() {
    _ = NSApplication.shared
    for direction in LayoutDirection.allCases {
      for size in [0.5, 1, 2.5] {
        for edge in SubtitleLook.Edge.allCases {
          let look = SubtitleLook(size: size, edge: edge, height: 0.5)
          let preview = SubtitleSample(look: look).frame(width: 350)
            .environment(\.layoutDirection, direction)
          let measured = NSHostingView(rootView: preview).fittingSize
          #expect(measured.width == 350 && measured.height > 0)
        }
      }
    }
  }

  @Test func subtitlesKeepClearOfThePanelAboveTheControls() {
    let film = CGSize(width: 1920, height: 1080)
    let smallest = WindowGeometry.minimum(for: film, hasPanel: true)
    #expect(!PanelLayer.fitsBesideControls(in: smallest.width))
    for width in [smallest.width, 615, 616, 617] {
      #expect(PanelLayer.subtitleInset(in: width) == PanelLayer.width)
    }
    // In a portrait window the panel leaves too little room for a line beside it.
    #expect(PanelLayer.subtitleInset(in: WindowGeometry.least.width) == 0)
  }

  @Test(arguments: LayoutDirection.allCases)
  func sidebarRowsStayInPlace(_ direction: LayoutDirection) async throws {
    _ = NSApplication.shared
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let session = Session(preferences: Preferences(store: store), isPrivate: true)
    let window = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 900, height: 610),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    var heights: [CGFloat] = []
    @ViewBuilder func content(_ panel: Session.Panel) -> some View {
      switch panel {
      case .video: VideoPanel(session: session)
      case .audio: AudioPanel(session: session)
      default: SubtitlePanel(session: session)
      }
    }
    for panel in [Session.Panel.video, .audio, .subtitles] {
      heights = []
      let view = NSHostingView(
        rootView: content(panel)
          .fixedSize(horizontal: false, vertical: true)
          .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { heights.append($0) }
          .frame(width: PanelLayer.width - Layout.margin)
          .environment(\.layoutDirection, direction))
      view.sizingOptions = []
      window.contentView = view
      window.center()
      window.makeKeyAndOrderFront(nil)
      try await Task.sleep(for: .milliseconds(260))
      session.downloadingCaptions = true
      session.picture.isMirrored = true
      session.preferences.subtitles.followsSystem.toggle()
      session.player.rate = 1.5
      session.player.subtitleDelay = 0.1
      try await Task.sleep(for: .milliseconds(80))
      session.downloadingCaptions = false
      session.picture.isMirrored = false
      session.preferences.subtitles.followsSystem.toggle()
      session.player.rate = 1
      session.player.subtitleDelay = 0
      try await Task.sleep(for: .milliseconds(80))
      #expect(Set(heights).count == 1, "\(panel) \(heights)")
      window.contentView = nil
    }
  }

  @Test(arguments: LayoutDirection.allCases)
  func outputChangesKeepTheirSpace(_ direction: LayoutDirection) async throws {
    _ = NSApplication.shared
    let outputs = try await XVPMacAudioOutput.choices()
    func height(switching: Bool) -> CGFloat {
      let control = AudioOutputControl(
        current: nil, outputs: outputs, isSwitching: switching, choose: { _ in }
      )
      .controlSize(.small)
      .frame(width: 276)
      .environment(\.layoutDirection, direction)
      return NSHostingView(rootView: control).fittingSize.height
    }
    let idle = height(switching: false)
    #expect(idle > 0)
    #expect(height(switching: true) == idle)
  }

  @Test func selectingTheCurrentOutputDoesNothing() async throws {
    let outputs = try await XVPMacAudioOutput.choices()
    var selections: [XVPMacAudioOutput?] = []
    let system = AudioOutputControl(current: nil, outputs: outputs, isSwitching: false) {
      selections.append($0)
    }
    system.selection.wrappedValue = nil
    #expect(selections.isEmpty)
    if let speaker = outputs.first {
      let device = AudioOutputControl(current: speaker, outputs: outputs, isSwitching: false) {
        selections.append($0)
      }
      system.selection.wrappedValue = speaker.id
      device.selection.wrappedValue = speaker.id
      device.selection.wrappedValue = nil
      #expect(selections == [speaker, nil])
    }
  }
}
