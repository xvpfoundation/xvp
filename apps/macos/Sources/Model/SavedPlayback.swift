import AppKit
import UniformTypeIdentifiers
import XVP

/// Sessions are explicit documents. Private playback never writes one.
nonisolated struct SavedPlayback: Codable, Equatable {
  static let suffix = "xvpsession"
  let files: [URL]
  let index: Int
  let position: TimeInterval

  init?(files: [URL], index: Int, position: TimeInterval) {
    guard files.indices.contains(index), files.count <= 10000, position.isFinite,
      (0...31_536_000).contains(position),
      files.allSatisfy({ url in
        url.isFileURL && (url.host ?? "").isEmpty && url.query == nil && url.fragment == nil
          && !url.path.contains(where: \.isNewline)
          && [.video, .audio].contains(MediaLibrary.kind(of: url))
      })
    else { return nil }
    self.files = files
    self.index = index
    self.position = position
  }

  static func recognizes(_ url: URL) -> Bool {
    url.isFileURL && url.pathExtension.lowercased() == suffix && !MediaFiles.isFolder(url)
  }

  static func decode(_ data: Data) throws -> Self {
    let source = try JSONDecoder().decode(Self.self, from: data)
    guard let checked = Self(files: source.files, index: source.index, position: source.position)
    else {
      throw CocoaError(.fileReadCorruptFile)
    }
    return checked
  }

  @concurrent static func read(_ url: URL) async throws -> Self {
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    let limit = 4 << 20
    guard let data = try file.read(upToCount: limit + 1), data.count <= limit else {
      throw CocoaError(.fileReadCorruptFile)
    }
    return try decode(data)
  }

  @concurrent func write(to url: URL, playlist: Bool) async throws {
    let data: Data
    if playlist {
      data = Data(
        (["#EXTM3U"] + files.map { $0.path(percentEncoded: false) } + [""]).joined(separator: "\n")
          .utf8)
    } else {
      data = try JSONEncoder().encode(self)
      guard data.count <= 4 << 20 else { throw CocoaError(.fileWriteOutOfSpace) }
    }
    try data.write(to: url, options: .atomic)
  }
}

extension Session {
  struct PendingMarker {
    let url: URL
    let time: Double
  }

  var markers: [History.Marker] {
    guard mayRemember, let url else { return [] }
    return history[url]?.markers ?? []
  }

  var canMark: Bool {
    guard mayRemember, canSeek, !player.isLive, let url else { return false }
    return history[url] != nil
  }

  func beginMarker() {
    guard canMark, let url else { return }
    pendingMarker = PendingMarker(url: url, time: player.currentTime)
  }

  func permitsPreview(at time: TimeInterval) -> Bool {
    !preferences.hidesSpoilers || time <= (scrubbing.origin ?? player.currentTime)
  }

  var canSaveSession: Bool {
    !isPrivate && !player.isLive && queue.currentIndex != nil
      && queue.items.allSatisfy { $0.source.url?.isFileURL == true }
  }

  func saveSession(playlist: Bool) async {
    guard canSaveSession, let index = queue.currentIndex else { return }
    let files = queue.items.compactMap(\.source.url)
    guard let saved = SavedPlayback(files: files, index: index, position: player.currentTime) else {
      problem = Problem(
        title: String(localized: .macSaveFailed), reason: String(localized: .macSessionHelp))
      return
    }
    let panel = NSSavePanel()
    let suffix = playlist ? "m3u" : SavedPlayback.suffix
    panel.allowedContentTypes = [UTType(filenameExtension: suffix) ?? .data]
    panel.nameFieldStringValue =
      files[index].deletingPathExtension().lastPathComponent + "." + suffix
    panel.message = String(localized: playlist ? .macPlaylistHelp : .macSessionHelp)
    guard await panel.begin() == .OK, let file = panel.url else { return }
    do { try await saved.write(to: file, playlist: playlist) } catch {
      problem = Problem(
        title: String(localized: .macSaveFailed), reason: error.localizedDescription)
    }
  }
}

extension Session {
  /// Undo still belongs to this playlist when playback advances to another item.
  func removeItems(_ ids: Set<PlaybackQueue.Item.ID>, undo: UndoManager?) {
    let current = queue.currentItem?.id
    let list = playlistID
    let removed = queue.items.enumerated().filter {
      ids.contains($0.element.id) && $0.element.id != current
    }
    guard !removed.isEmpty else { return }
    let removedIDs = Set(removed.map { $0.element.id })
    undo?.registerUndo(withTarget: self) { [weak undo] session in
      MainActor.assumeIsolated {
        guard session.playlistID == list else { return }
        var restored = session.queue.items
        let existing = Set(restored.map(\.id))
        for (index, item) in removed where !existing.contains(item.id) {
          restored.insert(item, at: min(index, restored.count))
        }
        session.queue.items = restored
        undo?.registerUndo(withTarget: session) { [weak undo] target in
          MainActor.assumeIsolated {
            if target.playlistID == list { target.removeItems(removedIDs, undo: undo) }
          }
        }
      }
    }
    undo?.setActionName(String(localized: .macRemoveFromPlaylist))
    queue.items.removeAll { removedIDs.contains($0.id) }
  }
}
