import AppKit
import Observation
import XVP

struct MediaSource: Identifiable {
  let id = UUID()
  let url: URL
  let autoplay: Bool
  let scoped: Bool

  var title: String {
    url.isFileURL ? url.deletingPathExtension().lastPathComponent : url.host ?? "Stream"
  }

  static func stream(_ address: String) -> URL? {
    guard let url = URL(string: address.trimmingCharacters(in: .whitespacesAndNewlines)),
      !url.isFileURL, accepts(url)
    else { return nil }
    return url
  }

  static func accepts(_ url: URL) -> Bool {
    guard url.user == nil, url.password == nil else { return false }
    if url.isFileURL {
      return ["", "localhost"].contains(url.host?.lowercased() ?? "")
        && url.path.hasPrefix("/") && !url.hasDirectoryPath
    }
    guard let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
      url.host?.isEmpty == false
    else { return false }
    return url.port.map { (1...65535).contains($0) } ?? true
  }

  // A file on a mounted volume can block during metadata lookup.
  @concurrent static func isRegularFile(_ url: URL) async -> Bool {
    let file = url.resolvingSymlinksInPath()
    return (try? file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true
  }
}

/// One session for the window and its menu commands.
@MainActor @Observable
final class DesktopPlayback {
  let player = XVPPlayer(handleAudioInterruptions: true)
  private(set) var source: MediaSource?
  private(set) var problem: String?
  var actionError: String?
  var showingURL = false
  private(set) var choosingFile = false
  var speed: Float = 1 { didSet { player.setRate(speed) } }
  var volume: Float = 1 {
    didSet {
      player.volume = volume
      player.isMuted = false
    }
  }

  @ObservationIgnored private(set) var selection: Task<Void, Never>?
  @ObservationIgnored private var retiring: Task<Void, Never>?

  var modal: Bool { showingURL || choosingFile || actionError != nil }
  var canPlay: Bool { player.state != .idle && player.state != .failed }

  // Play and pause can change intent while a reader is loading. Commands
  // against an actual track or timeline must wait for an active output.
  var hasOutput: Bool {
    switch player.state {
    case .paused, .buffering, .playing, .ended: true
    case .idle, .loading, .reconnecting, .failed: false
    }
  }

  var seekRange: ClosedRange<Double>? {
    guard hasOutput, let range = player.seekableRange,
      range.lowerBound < range.upperBound
    else { return nil }
    return range
  }

  var canSeek: Bool { seekRange != nil }
  var canStep: Bool { canSeek && player.canStepForward }
  var trackMedia: XVPMedia? { hasOutput ? player.media : nil }

  func showExample() {
    guard selection == nil, source == nil,
      let sample = Bundle.main.url(forResource: "Night Signal", withExtension: "mp4")
    else { return }
    select(sample, autoplay: false)
  }

  func openFile() {
    guard !modal, let window = NSApp.keyWindow else { return }
    let panel = NSOpenPanel()
    panel.canChooseDirectories = false
    panel.allowsMultipleSelection = false
    choosingFile = true
    let previous = source?.id
    panel.beginSheetModal(for: window) { response in
      self.choosingFile = false
      guard response == .OK, let url = panel.url, self.source?.id == previous else { return }
      self.select(url)
    }
  }

  func select(_ url: URL, autoplay: Bool = true) {
    guard MediaSource.accepts(url) else {
      actionError = XVPError.invalidSource.localizedDescription
      return
    }
    // A rejected URL cannot supersede a valid pending selection. Clear
    // previous errors here so a later rejection survives its completion.
    selection?.cancel()
    actionError = nil
    selection = Task {
      guard !Task.isCancelled else { return }
      let scoped = url.isFileURL && url.startAccessingSecurityScopedResource()
      if url.isFileURL {
        let regular = await MediaSource.isRegularFile(url)
        guard regular, !Task.isCancelled else {
          if scoped { url.stopAccessingSecurityScopedResource() }
          if !Task.isCancelled { actionError = "Choose a readable media file." }
          return
        }
      }
      retireSource()
      problem = nil
      showingURL = false
      source = MediaSource(url: url, autoplay: autoplay, scoped: scoped)
    }
  }

  func load(_ item: MediaSource) async {
    await retiring?.value
    guard !Task.isCancelled, source?.id == item.id else { return }
    do {
      try await player.open(item.url, autoplay: item.autoplay)
    } catch is CancellationError {
    } catch {
      if source?.id == item.id { problem = error.localizedDescription }
    }
  }

  func close() {
    selection?.cancel()
    selection = nil
    retireSource()
    source = nil
  }

  private func retireSource() {
    guard let source else { return }
    player.close()
    guard source.scoped else { return }
    // A replacement may arrive during an earlier drain. Never close its
    // player from a late cleanup, or release a scope while Rust is reading.
    let previous = retiring
    retiring = Task { [player] in
      await previous?.value
      do {
        try await player.shutdown()
        source.url.stopAccessingSecurityScopedResource()
      } catch {
        // Keep access if the worker has not been confirmed stopped.
      }
    }
  }

  func togglePlayback() {
    if player.wantsPlayback { player.pause() } else { player.play() }
  }

  func skip(_ seconds: Double) {
    perform { [self] in
      guard canSeek else { return }
      try await player.skip(seconds)
    }
  }

  func step() {
    perform { [self] in
      guard canStep else { return }
      _ = try await player.stepForward()
    }
  }

  func perform(_ action: @escaping @MainActor () async throws -> Void) {
    guard hasOutput, let id = source?.id else { return }
    Task {
      guard source?.id == id, hasOutput else { return }
      do { try await action() } catch is CancellationError {} catch {
        if source?.id == id, hasOutput { actionError = error.localizedDescription }
      }
    }
  }
}
