import AppKit
import XVP

final class AppDelegate: NSObject, NSApplicationDelegate {
  private var arriving: [URL] = []
  private let privateLaunch = ProcessInfo.processInfo.arguments.contains("--private")

  func applicationWillFinishLaunching(_ notification: Notification) {
    NSWindow.allowsAutomaticWindowTabbing = false
    // The package runs without a bundle too, where the system would show no window.
    NSApp.setActivationPolicy(.regular)
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    NSApp.servicesProvider = self
    NSApp.activate()
    // The menus have these keys too, and they come before the text field.
    NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
      MainActor.assumeIsolated { Self.editsText(event) } ? nil : event
    }
    for name in [
      NSWorkspace.screensDidSleepNotification, NSWorkspace.sessionDidResignActiveNotification,
    ] {
      NSWorkspace.shared.notificationCenter.addObserver(forName: name, object: nil, queue: .main) {
        _ in
        MainActor.assumeIsolated {
          for player in Windows.shared.players { player.session.pauseUnwatched() }
        }
      }
    }
    // Files that somebody opened the application with can come a moment later.
    Task {
      try? await Task.sleep(for: .milliseconds(120))
      guard Windows.shared.players.isEmpty else { return }
      if privateLaunch {
        Windows.shared.showPrivateWelcome()
      } else {
        Windows.shared.show(.welcome)
      }
    }
  }

  /// Whether a text field took a Command key with an arrow, which moves its cursor.
  private static func editsText(_ event: NSEvent) -> Bool {
    let arrows: [NSEvent.SpecialKey] = [.leftArrow, .rightArrow, .upArrow, .downArrow]
    guard event.modifierFlags.contains(.command), let key = event.specialKey,
      arrows.contains(key), let text = event.window?.firstResponder as? NSTextView
    else { return false }
    text.keyDown(with: event)
    return true
  }

  @objc func playSelection(
    _ pasteboard: NSPasteboard, userData: String?,
    error: AutoreleasingUnsafeMutablePointer<NSString?>
  ) {
    guard let items = pasteboard.pasteboardItems, items.count == 1, let item = items.first,
      let text = item.string(forType: .URL) ?? item.string(forType: .string)
    else {
      error.pointee = String(localized: .macSelectAddress) as NSString
      return
    }
    do {
      let url = try MediaAddress.selection(text)
      NSApp.activate()
      Windows.shared.open([url], privately: privateLaunch ? true : nil)
    } catch let refusal {
      error.pointee = refusal.localizedDescription as NSString
    }
  }

  /// Finder can send files that belong together one by one, and in any order.
  func application(_ application: NSApplication, open urls: [URL]) {
    arriving += urls
    guard arriving.count == urls.count else { return }
    Task {
      try? await Task.sleep(for: .milliseconds(60))
      let all = MediaLibrary.sorted(arriving)
      arriving = []
      Windows.shared.open(
        all, privately: privateLaunch ? true : nil)
    }
  }

  /// The system adds the windows and the last films.
  func applicationDockMenu(_ sender: NSApplication) -> NSMenu? {
    let menu = NSMenu()
    if let film = Windows.shared.front {
      menu.addItem(
        item(
          film.isPlaying ? String(localized: .macPause) : String(localized: .macPlay),
          symbol: film.isPlaying ? "pause" : "play", #selector(togglePlayback)))
      if film.queue.hasNext {
        menu.addItem(
          item(String(localized: .macPlayNext), symbol: "forward.end", #selector(playNext)))
      }
      menu.addItem(.separator())
    }
    menu.addItem(item(String(localized: .macOpenDialog), symbol: "folder", #selector(pickFiles)))
    return menu
  }

  private func item(_ title: String, symbol: String, _ action: Selector) -> NSMenuItem {
    let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
    item.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
    item.target = self
    return item
  }

  @objc private func togglePlayback() { Windows.shared.front?.togglePlayback() }

  @objc private func playNext() { Windows.shared.front?.playNext() }

  @objc private func pickFiles() {
    NSApp.activate()
    Task { await Windows.shared.pickFiles() }
  }

  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
    if !hasVisibleWindows, Windows.shared.players.isEmpty { Windows.shared.show(.welcome) }
    return true
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
    // A new film has no window yet while it opens.
    Preferences.shared.quitsWithLastWindow && Windows.shared.players.isEmpty
  }

  /// Waits for the small windows to close before the application ends.
  private var farewell: Timer?

  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    let small = Windows.shared.smallWindows
    guard !small.isEmpty else { return .terminateNow }
    // A window that is left behind takes the system's part of it down, for every application.
    for window in small { window.stop() }
    let end = ContinuousClock.now + .seconds(1)
    // A task would wait forever if one asks the application to end. A timer does not.
    let timer = Timer(timeInterval: 0.02, repeats: true) { [weak self] _ in
      MainActor.assumeIsolated {
        guard let self, let farewell = self.farewell else { return }
        if small.contains(where: \.isActive), .now < end { return }
        farewell.invalidate()
        self.farewell = nil
        NSApp.reply(toApplicationShouldTerminate: true)
      }
    }
    farewell = timer
    RunLoop.main.add(timer, forMode: .common)
    return .terminateLater
  }

  func applicationWillTerminate(_ notification: Notification) {
    Windows.shared.savePlaces()
    History.shared.write()
  }

  func applicationSupportsSecureRestorableState(_ app: NSApplication) -> Bool { true }
}
