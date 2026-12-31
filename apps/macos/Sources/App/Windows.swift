import AppKit
import Observation
import SwiftUI
import XVP

/// Opens windows, and knows which film is in front. The menus act on that one.
@Observable final class Windows {
  static let shared = Windows()
  var privateWelcome = false
  var privateAddress = false
  private(set) weak var keyWindow: NSWindow?

  init() {
    // A settings or Welcome window can take the keyboard without changing the front film.
    let center = NotificationCenter.default
    center.addObserver(
      self, selector: #selector(becameKey), name: NSWindow.didBecomeKeyNotification, object: nil)
    center.addObserver(
      self, selector: #selector(resignedKey), name: NSWindow.didResignKeyNotification, object: nil)
  }

  @objc private func becameKey(_ note: Notification) {
    keyWindow = note.object as? NSWindow
  }

  @objc private func resignedKey(_ note: Notification) {
    if note.object as? NSWindow === keyWindow { keyWindow = nil }
  }

  var welcomeIsKey: Bool {
    guard let keyWindow else { return false }
    return keyWindow === others[.welcome]
  }

  var openPrivately: Bool {
    if welcomeIsKey { return privateWelcome }
    return front?.isPrivate ?? false
  }

  func showPrivateWelcome() {
    privateWelcome = true
    show(.welcome)
  }
  func address(privately: Bool) {
    privateAddress = privately
    show(.address)
  }
  private(set) var players: [PlayerWindowController] = []
  /// The film in front. Nil if there is none.
  private(set) var front: Session?
  @ObservationIgnored private var others: [Other: NSWindow] = [:]
  @ObservationIgnored private var closing: [Other: any NSObjectProtocol] = [:]

  /// Windows without a film. There is one of each.
  enum Other: Hashable { case welcome, address, inspector, shortcuts, about }

  /// Films without a window whose small window still closes.
  @ObservationIgnored private var leaving: [Session] = []

  /// The small windows that are open.
  var smallWindows: [PictureInPicture] {
    (players.map(\.session) + leaving).map(\.player.pictureInPicture).filter(\.isActive)
  }

  // MARK: Films

  /// Open files and addresses. Everything that came at once goes in one window.
  func open(
    _ urls: [URL], in session: Session? = nil, privately: Bool? = nil, fromStart: Bool = false
  ) {
    let isolated = session?.isPrivate ?? privately ?? openPrivately
    let current = front?.isPrivate == isolated ? front : nil
    let urls = urls.filter { MediaAddress.accepts($0) }
    guard !urls.isEmpty else { return }
    let onlySubtitles = urls.allSatisfy(MediaFiles.isSubtitles)
    if onlySubtitles, session == nil, current == nil {
      Task { await pickFiles(privately: isolated, captions: urls) }
      return
    }
    if let target = session
      ?? (onlySubtitles || !Preferences.shared.opensInNewWindow ? current : nil)
    {
      target.skipInitialResume = fromStart
      target.open(urls)
      target.window?.bringToFront()
    } else if let open = players.first(where: {
      $0.session.isPrivate == isolated && [$0.session.url ?? $0.session.openingURL] == urls
    }) {
      // The same film twice helps nobody.
      if fromStart {
        if open.session.url == nil {
          open.session.skipInitialResume = true
        } else {
          open.session.startOver()
        }
      }
      open.bringToFront()
    } else {
      let controller = PlayerWindowController(session: Session(isPrivate: isolated))
      controller.session.skipInitialResume = fromStart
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
    alert.messageText = String(localized: .macOpenTheFilmFirst)
    alert.informativeText = String(localized: .macThenAddItsSubtitlesOrDropThem)
    Task { await ask(alert) }
  }

  /// Ask on a window. An alert of its own would stop every film until somebody answers.
  @discardableResult private func ask(_ alert: NSAlert) async -> NSApplication.ModalResponse {
    if front == nil { show(.welcome) }
    guard let window = others[.welcome] ?? front?.window?.window else { return .cancel }
    return await alert.beginSheetModal(for: window)
  }

  func locateMissingFile(in session: Session) async {
    guard let original = session.url, let window = session.window?.window else { return }
    let panel = NSOpenPanel()
    panel.message = String(localized: .macLocateTheOriginalFileToKeepYour)
    guard await panel.beginSheetModal(for: window) == .OK, let file = panel.url,
      original == session.url
    else { return }
    guard [.video, .audio].contains(MediaLibrary.kind(of: file)) else {
      session.problem = Session.Problem(
        title: String(localized: .macDropError),
        reason: String(localized: .macLocateTheOriginalFileToKeepYour))
      return
    }
    if session.mayRemember, let entry = History.shared[original], file != original {
      if History.shared[file] != nil {
        let alert = NSAlert()
        alert.messageText = file.lastPathComponent
        alert.informativeText = String(localized: .macMergeHistory)
        alert.addButton(withTitle: String(localized: .macCombine))
        alert.addButton(withTitle: String(localized: .macCancel))
        guard await alert.beginSheetModal(for: window) == .alertFirstButtonReturn else { return }
      }
      Posters.shared.forget(original)
      History.shared.move(entry, to: file)
    }
    session.open([file])
  }

  /// Open a film again, wherever it is now.
  func open(_ entry: History.Entry, fromStart: Bool = false) async {
    if let url = await History.locate(entry) {
      if url != entry.url { History.shared.move(entry, to: url) }
      return open([url], privately: false, fromStart: fromStart)
    }
    let alert = NSAlert()
    alert.messageText = String(localized: .macCannotBeFound(entry.title))
    alert.informativeText = String(localized: .macItWasMovedRenamedOrDeletedOr)
    alert.addButton(withTitle: String(localized: .macLocate))
    alert.addButton(withTitle: String(localized: .macCancel))
    alert.addButton(withTitle: String(localized: .macRemoveFromRecents))
    let choice = await ask(alert)
    if choice == .alertThirdButtonReturn { forget(entry) }
    guard choice == .alertFirstButtonReturn else { return }
    let panel = NSOpenPanel()
    panel.message = String(localized: .macLocateTheOriginalFileToKeepYour)
    guard await panel.begin() == .OK, let replacement = panel.url else { return }
    guard DropKind.intent([replacement]) == .media, !MediaFiles.isList(replacement) else {
      let warning = NSAlert()
      warning.messageText = String(localized: .macDropError)
      warning.informativeText = String(localized: .macLocateTheOriginalFileToKeepYour)
      await ask(warning)
      return
    }
    if History.shared[replacement] != nil, replacement != entry.url {
      let confirm = NSAlert()
      confirm.messageText = replacement.lastPathComponent
      confirm.informativeText = String(localized: .macMergeHistory)
      confirm.addButton(withTitle: String(localized: .macCombine))
      confirm.addButton(withTitle: String(localized: .macCancel))
      guard await ask(confirm) == .alertFirstButtonReturn else { return }
    } else if entry.url.lastPathComponent != replacement.lastPathComponent {
      let confirm = NSAlert()
      confirm.messageText = String(localized: .macUseThisFileInstead)
      confirm.informativeText = replacement.lastPathComponent
      confirm.addButton(withTitle: String(localized: .macUseFile))
      confirm.addButton(withTitle: String(localized: .macCancel))
      guard await ask(confirm) == .alertFirstButtonReturn else { return }
    }
    Posters.shared.forget(entry.url)
    History.shared.move(entry, to: replacement)
    open([replacement], privately: false, fromStart: fromStart)
  }

  /// Take a film out of the lists of this application and of the system.
  func forget(_ entry: History.Entry) {
    let index = History.shared.entries.firstIndex(of: entry) ?? 0
    NSApp.keyWindow?.undoManager?.registerUndo(withTarget: self) { _ in
      MainActor.assumeIsolated {
        History.shared.restore(entry, at: index)
        if Preferences.shared.remembersHistory, entry.url.isFileURL {
          NSDocumentController.shared.noteNewRecentDocumentURL(entry.url)
        }
      }
    }
    Posters.shared.forget(entry.url)
    History.shared.remove(entry)
    // The system has no way to take out only one.
    NSDocumentController.shared.clearRecentDocuments(nil)
    for entry in History.shared.entries.prefix(10).reversed() where entry.url.isFileURL {
      NSDocumentController.shared.noteNewRecentDocumentURL(entry.url)
    }
  }

  func confirmForgetAll() async {
    let alert = NSAlert()
    alert.messageText = String(localized: .macClearHistoryPlaybackPositionsAndPreviews)
    alert.addButton(withTitle: String(localized: .macCancel))
    alert.addButton(withTitle: String(localized: .macClearHistory)).hasDestructiveAction = true
    if await ask(alert) == .alertSecondButtonReturn { forgetAll() }
  }

  func clearArtwork() {
    Posters.shared.forgetAll()
    for controller in players {
      controller.session.player.nowPlaying?.artwork = nil
    }
  }

  func forgetAll() {
    clearArtwork()
    History.shared.clear()
    NSDocumentController.shared.clearRecentDocuments(nil)
  }

  func pickFiles(privately: Bool? = nil, captions: [URL] = []) async {
    let isolated = privately ?? openPrivately
    let panel = NSOpenPanel()
    panel.canChooseDirectories = true
    panel.allowsMultipleSelection = true
    panel.message =
      captions.isEmpty
      ? String(localized: .macChooseFilmsSongsOrAFolder)
      : String(localized: .macChooseTheVideoForTheseSubtitles)
    if await panel.begin() == .OK, panel.urls.contains(where: { !MediaFiles.isSubtitles($0) }) {
      open(panel.urls + captions, privately: isolated)
    }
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
    if other == .welcome { privateWelcome = false }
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

  static func welcomeWindow(history: History) -> NSWindow {
    let frame = NSRect(x: 0, y: 0, width: 764, height: 412)
    let window = NSWindow(
      contentRect: frame,
      styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
      backing: .buffered, defer: false)
    window.title = String(localized: .macWelcomeToXvp)
    window.titleVisibility = .hidden
    window.titlebarAppearsTransparent = true
    window.isMovableByWindowBackground = true
    window.collectionBehavior = [.fullScreenPrimary, .managed]
    window.contentMinSize = NSSize(width: 360, height: 380)
    let view = NSHostingView(rootView: WelcomeView(history: history))
    view.sizingOptions = []
    view.safeAreaRegions = []
    view.frame = frame
    view.autoresizingMask = [.width, .height]
    window.contentView?.addSubview(view)
    return window
  }

  private func make(_ other: Other) -> NSWindow {
    let window: NSWindow
    switch other {
    case .welcome:
      window = Self.welcomeWindow(history: .shared)
    case .address:
      window = NSWindow(contentViewController: NSHostingController(rootView: AddressView()))
      window.title = String(localized: .macOpenLocation)
      window.styleMask = [.titled, .closable]
    case .inspector:
      let panel = NSPanel(contentViewController: NSHostingController(rootView: InspectorView()))
      panel.styleMask = [.titled, .closable, .resizable, .utilityWindow]
      panel.isFloatingPanel = true
      panel.hidesOnDeactivate = true
      panel.becomesKeyOnlyIfNeeded = true
      panel.title = String(localized: .macInspector)
      window = panel
    case .about:
      let host = NSHostingController(rootView: AboutView())
      host.safeAreaRegions = []
      window = NSWindow(contentViewController: host)
      window.title = String(localized: .macAboutXvp)
      window.styleMask = [.titled, .closable, .fullSizeContentView]
      window.titleVisibility = .hidden
      window.titlebarAppearsTransparent = true
      window.isMovableByWindowBackground = true
      window.collectionBehavior = [.fullScreenAuxiliary, .moveToActiveSpace]
    case .shortcuts:
      window = NSWindow(contentViewController: NSHostingController(rootView: ShortcutsView()))
      window.title = String(localized: .macKeyboardShortcuts)
      window.styleMask = [.titled, .closable]
    }
    window.isReleasedWhenClosed = false
    window.isRestorable = false
    window.tabbingMode = .disallowed
    // The view says its size only after a layout, and the middle needs the size.
    window.layoutIfNeeded()
    if other != .welcome, let size = window.contentViewController?.view.fittingSize, size.width > 0
    {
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
