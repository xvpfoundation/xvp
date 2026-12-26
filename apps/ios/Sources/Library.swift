import Foundation
import Observation
import XVP

/// What was played lately, and where it stopped.
@MainActor @Observable
final class Library {
  struct Entry: Identifiable, Codable, Equatable {
    enum Place: Codable, Equatable {
      case address(URL)
      /// A bookmark finds a file again, even if it moved.
      case file(Data)
    }
    var id = UUID()
    let title: String
    fileprivate(set) var place: Place
    var position: TimeInterval = 0
    var duration: TimeInterval?

    /// From 0 to 1, for something that was not watched to the end.
    var progress: Double? {
      guard let duration, duration > 0, position > 5, position < duration * 0.95 else { return nil }
      return position / duration
    }
  }

  private(set) var entries: [Entry] = []
  private let file = URL.applicationSupportDirectory.appending(path: "recents.json")

  init() {
    guard let data = try? Data(contentsOf: file) else { return }
    entries = (try? JSONDecoder().decode([Entry].self, from: data)) ?? []
  }

  /// Put an address or a file at the top.
  func add(_ url: URL) -> Entry {
    let place: Entry.Place
    if url.isFileURL {
      let isScoped = url.startAccessingSecurityScopedResource()
      defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
      place = (try? url.bookmarkData()).map(Entry.Place.file) ?? .address(url)
    } else {
      place = .address(url)
    }
    let title = MediaSource(url).suggestedTitle ?? url.absoluteString
    // Two films can have the same name. The same file can have another bookmark by now.
    let known = entries.firstIndex { entry in
      guard url.isFileURL else { return entry.place == place }
      return entry.isFile && entry.url?.standardizedFileURL == url.standardizedFileURL
    }
    var entry = known.map { entries.remove(at: $0) } ?? Entry(title: title, place: place)
    entry.place = place
    entries.insert(entry, at: 0)
    if entries.count > 30 { remove(at: IndexSet(30..<entries.count)) } else { save() }
    return entry
  }

  func remember(_ position: TimeInterval, of duration: TimeInterval?, for id: Entry.ID) {
    guard let index = entries.firstIndex(where: { $0.id == id }) else { return }
    entries[index].position = position
    entries[index].duration = duration
    save()
  }

  func remove(at offsets: IndexSet) {
    for index in offsets { deleteCopy(of: entries[index]) }
    entries.remove(atOffsets: offsets)
    save()
  }

  func remove(_ id: Entry.ID) {
    if let index = entries.firstIndex(where: { $0.id == id }) { remove(at: [index]) }
  }

  /// Other applications can hand over a copy, which the system leaves in this folder. Nobody
  /// else can delete it. A file from anywhere else belongs to the viewer.
  private func deleteCopy(of entry: Entry) {
    // As parts, because one address can end in a slash and the other not.
    let inbox = URL.documentsDirectory.appending(path: "Inbox").resolvingSymlinksInPath()
    guard entry.isFile, let url = entry.url,
      url.resolvingSymlinksInPath().pathComponents.dropLast() == inbox.pathComponents[...]
    else { return }
    try? FileManager.default.removeItem(at: url)
  }

  private func save() {
    try? FileManager.default.createDirectory(
      at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
    try? JSONEncoder().encode(entries).write(to: file, options: .atomic)
  }
}

extension Library.Entry {
  var isFile: Bool { if case .file = place { true } else { false } }

  /// The address, or nil if the file is gone.
  var url: URL? {
    switch place {
    case .address(let url): return url
    case .file(let bookmark):
      var isStale = false
      return try? URL(resolvingBookmarkData: bookmark, bookmarkDataIsStale: &isStale)
    }
  }
}
