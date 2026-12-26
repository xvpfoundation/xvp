import AppKit
import Observation
import SwiftUI
import XVP

/// Opens windows, and knows which film is in front. The menus act on that one.
@Observable final class Windows {
  static let shared = Windows()

  private(set) var players: [PlayerWindowController] = []
  /// The film in front. Nil if there is none.
  private(set) var front: Session?
  @ObservationIgnored private var others: [Other: NSWindow] = [:]
  @ObservationIgnored private var closing: [Other: any NSObjectProtocol] = [:]

  /// Windows without a film. There is one of each.
  enum Other: Hashable { case welcome, address, inspector, shortcuts }

  /// Films without a window whose small window still closes.
  @ObservationIgnored private var leaving: [Session] = []

  /// The small windows that are open.
  var smallWindows: [PictureInPicture] {
    (players.map(\.session) + leaving).map(\.player.pictureInPicture).filter(\.isActive)
  }

  // MARK: Films

  /// Open files and addresses. Everything that came at once goes in one window.
  func open(_ urls: [URL], in session: Session? = nil) {
    let urls = urls.filter { MediaAddress.accepts($0) }
    guard !urls.isEmpty else { return }
    let onlySubtitles = urls.allSatisfy(MediaFiles.isSubtitles)
    if onlySubtitles, session == nil, front == nil { return askForFilm() }
    if let target = session ?? (onlySubtitles || !Preferences.shared.opensInNewWindow ? front : nil)
    {
      target.open(urls)
      target.window?.bringToFront()
    } else if let open = players.first(where: { [$0.session.url] == urls }) {
      // The same film twice helps nobody.
      open.bringToFront()
    } else {
      let controller = PlayerWindowController(session: Session())
      controller.onFront = { [weak self] in self?.cameToFront($0) }
      controller.onClose = { [weak self] in self?.closed($0) }
      players.append(controller)
      front = controller.session
      controller.showWhenReady()
      controller.session.open(urls)
    }
    others[.welcome]?.close()
  }

  /// Nothing that somebody opened can be played. Their window would stay empty, so it goes.
  func giveUp(_ session: Session, because problem: Session.Problem) {
    // First, because the application can end with its last window.
    if players.count == 1 { show(.welcome) }
    session.window?.discard()
    let alert = NSAlert()
    alert.messageText = problem.title
    alert.informativeText = problem.reason
    Task { await ask(alert) }
  }

  private func askForFilm() {
    let alert = NSAlert()
    alert.messageText = "Open the film first"
    alert.informativeText = "Then add its subtitles, or drop them on the window of the film."
    Task { await ask(alert) }
  }

  /// Ask on a window. An alert of its own would stop every film until somebody answers.
  @discardableResult private func ask(_ alert: NSAlert) async -> NSApplication.ModalResponse {
    if front == nil { show(.welcome) }
    guard let window = others[.welcome] ?? front?.window?.window else { return .cancel }
    return await alert.beginSheetModal(for: window)
  }

  /// Open a film again, wherever it is now.
  func open(_ entry: History.Entry) async {
    if let url = await History.locate(entry) {
      if url != entry.url { History.shared.move(entry, to: url) }
      return open([url])
    }
    let alert = NSAlert()
    alert.messageText = "“\(entry.title)” cannot be found"
    alert.informativeText = "It was moved, renamed or deleted, or its disk is not connected."
    alert.addButton(withTitle: "OK")
    alert.addButton(withTitle: "Remove from Recents")
    if await ask(alert) == .alertSecondButtonReturn { forget(entry) }
  }

  /// Take a film out of the lists of this application and of the system.
  func forget(_ entry: History.Entry) {
    Posters.shared.forget(entry.url)
    History.shared.remove(entry)
    // The system has no way to take out only one.
    NSDocumentController.shared.clearRecentDocuments(nil)
    for entry in History.shared.entries.prefix(10).reversed() where entry.url.isFileURL {
      NSDocumentController.shared.noteNewRecentDocumentURL(entry.url)
    }
  }

  func forgetAll() {
    Posters.shared.forgetAll()
    History.shared.clear()
    NSDocumentController.shared.clearRecentDocuments(nil)
  }

  func pickFiles() async {
    let panel = NSOpenPanel()
    panel.canChooseDirectories = true
    panel.allowsMultipleSelection = true
    panel.message = "Choose films, songs or a folder."
    if await panel.begin() == .OK { open(panel.urls) }
  }

  private func cameToFront(_ controller: PlayerWindowController) {
    if front !== controller.session { front = controller.session }
  }

  private func closed(_ controller: PlayerWindowController) {
    players.removeAll { $0 === controller }
    let session = controller.session
    if session.player.pictureInPicture.isActive {
      leaving.append(session)
      Task {
        try? await Task.sleep(for: .seconds(2))
        leaving.removeAll { $0 === session }
      }
    }
    if front === controller.session {
      let next = NSApp.orderedWindows.lazy.compactMap { window in
        self.players.first { $0.window === window }
      }
      front = next.first?.session
    }
  }

  /// Put a new window a little below the last one, if it would cover it.
  func arrange(_ window: NSWindow) {
    let taken = players.contains {
      $0.window !== window && $0.window.isVisible
        && abs($0.window.frame.minX - window.frame.minX) < 8
        && abs($0.window.frame.maxY - window.frame.maxY) < 8
    }
    guard taken, let screen = window.screen?.visibleFrame else { return }
    var frame = window.frame.offsetBy(dx: 28, dy: -28)
    if frame.maxX > screen.maxX || frame.minY < screen.minY {
      frame.origin = CGPoint(x: screen.minX, y: screen.maxY - frame.height)
    }
    window.setFrame(frame, display: false)
  }

  /// Write down how far everybody got.
  func savePlaces() { for player in players { player.session.savePlace() } }

  /// Whether a menu that opens now belongs to this film: one of its own window, or one of the
  /// menu bar while the film is in front.
  func opensMenu(of session: Session) -> Bool {
    if let window = NSApp.currentEvent?.window as? PlayerWindow {
      return window === session.window?.window
    }
    return front === session
  }

  // MARK: The others

  func show(_ other: Other) {
    if let window = others[other] { return window.makeKeyAndOrderFront(nil) }
    let window = make(other)
    others[other] = window
    window.makeKeyAndOrderFront(nil)
    closing[other] = NotificationCenter.default.addObserver(
      forName: NSWindow.willCloseNotification, object: window, queue: .main
    ) { [weak self] _ in MainActor.assumeIsolated { self?.letGo(of: other) } }
  }

  /// A closed window would go on with its work, such as asking for numbers every second.
  private func letGo(of other: Other) {
    if let observer = closing.removeValue(forKey: other) {
      NotificationCenter.default.removeObserver(observer)
    }
    let window = others.removeValue(forKey: other)
    for sheet in window?.sheets ?? [] { window?.endSheet(sheet) }
    // The window still needs itself until it is closed.
    Task { withExtendedLifetime(window) {} }
  }

  func close(_ other: Other) { others[other]?.close() }

  func toggleInspector() {
    if let inspector = others[.inspector], inspector.isVisible {
      inspector.close()
    } else {
      show(.inspector)
    }
  }

  private func make(_ other: Other) -> NSWindow {
    let window: NSWindow
    switch other {
    case .welcome:
      let controller = NSHostingController(rootView: WelcomeView())
      // The view goes up to the top edge, so the title bar needs no room of its own.
      controller.safeAreaRegions = []
      window = NSWindow(contentViewController: controller)
      window.title = "Welcome to XVP"
      window.titleVisibility = .hidden
      window.titlebarAppearsTransparent = true
      window.styleMask = [.titled, .closable, .miniaturizable, .fullSizeContentView]
      window.isMovableByWindowBackground = true
    case .address:
      window = NSWindow(contentViewController: NSHostingController(rootView: AddressView()))
      window.title = "Open Location"
      window.styleMask = [.titled, .closable]
    case .inspector:
      let panel = NSPanel(contentViewController: NSHostingController(rootView: InspectorView()))
      panel.styleMask = [.titled, .closable, .resizable, .utilityWindow]
      panel.isFloatingPanel = true
      panel.hidesOnDeactivate = true
      panel.becomesKeyOnlyIfNeeded = true
      panel.title = "Inspector"
      window = panel
    case .shortcuts:
      window = NSWindow(contentViewController: NSHostingController(rootView: ShortcutsView()))
      window.title = "Keyboard Shortcuts"
      window.styleMask = [.titled, .closable]
    }
    window.isReleasedWhenClosed = false
    window.isRestorable = false
    window.tabbingMode = .disallowed
    // The view says its size only after a layout, and the middle needs the size.
    window.layoutIfNeeded()
    if let size = window.contentViewController?.view.fittingSize, size.width > 0 {
      window.setContentSize(size)
    }
    window.center()
    if other == .inspector {
      // Out of the way of the film, until somebody puts it elsewhere.
      if let screen = NSScreen.main?.visibleFrame {
        window.setFrameTopLeftPoint(
          NSPoint(x: screen.maxX - window.frame.width - 20, y: screen.maxY - 20))
      }
      window.setFrameAutosaveName("Inspector")
    }
    return window
  }
}
