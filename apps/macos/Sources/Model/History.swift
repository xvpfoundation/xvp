import CryptoKit
import Foundation
import Observation
import Synchronization
import XVP

/// What was played, and where it stopped.
@Observable final class History {
  nonisolated struct Marker: Codable, Identifiable, Equatable {
    var id = UUID()
    var name: String
    var time: TimeInterval
  }

  nonisolated struct Entry: Codable, Identifiable, Equatable {
    var url: URL
    /// Finds the file again after somebody moved it.
    var bookmark: Data?
    var title: String
    var position: TimeInterval = 0
    var duration: TimeInterval = 0
    var date: Date
    var markers: [Marker]?
    var delays: [String: TimeInterval]?

    var id: URL { url }

    var remaining: TimeInterval? {
      guard duration.isFinite, position > 0, position < duration else { return nil }
      return (duration - position).rounded(.up)
    }

    @MainActor func preview(at fraction: Double) -> TimeInterval? {
      guard url.isFileURL, !MediaFiles.isAudio(url), duration.isFinite, duration > 0,
        fraction.isFinite
      else { return nil }
      return min(max(0, fraction) * duration, max(0, duration - 0.25))
    }

    /// How much of it was seen, from 0 to 1.
    var progress: Double { duration > 0 ? min(max(position / duration, 0), 1) : 0 }
  }

  static let shared = History(
    file: .applicationSupportDirectory.appending(path: "XVP/History.json"))

  /// The latest first.
  private(set) var entries: [Entry] = []

  @ObservationIgnored private let file: HistoryFile
  @ObservationIgnored private var saving: Task<Void, Never>?
  @ObservationIgnored private var writes = 0
  private static let limit = 100

  init(file: URL) {
    self.file = HistoryFile(file)
    if let data = try? Data(contentsOf: file) {
      entries = ((try? JSONDecoder().decode([Entry].self, from: data)) ?? []).filter {
        Self.canRemember($0.url)
      }
    }
  }

  subscript(url: URL) -> Entry? { entries.first { $0.url == url } }

  /// Where to go on, or nil for the beginning.
  func position(of url: URL) -> TimeInterval? {
    self[url].flatMap { $0.position > 0 ? $0.position : nil }
  }

  /// The same for all of them, for whoever asks about a whole folder.
  var positions: [URL: TimeInterval] {
    let known = entries.filter { $0.position > 0 }.map { ($0.url, $0.position) }
    return Dictionary(known) { first, _ in first }
  }

  /// Somebody opened this. It moves to the top.
  nonisolated static func canRemember(_ url: URL) -> Bool {
    url.isFileURL
      || (url.query == nil && url.fragment == nil && url.user == nil
        && url.password == nil && url.pathComponents.allSatisfy { $0.count < 64 })
  }

  func restore(_ entry: Entry, at index: Int) {
    guard self[entry.url] == nil, Self.canRemember(entry.url) else { return }
    entries.insert(entry, at: min(index, entries.count))
    if entries.count > Self.limit { entries.removeLast() }
    save()
  }

  func open(_ url: URL, title: String, at date: Date = .now) {
    guard Self.canRemember(url) else { return }
    var entry = self[url] ?? Entry(url: url, title: title, date: date)
    entry.title = title
    entry.date = date
    entries.removeAll { $0.url == url }
    entries.insert(entry, at: 0)
    while entries.count > Self.limit {
      // A hundred songs do not take the place in a film away.
      let last = entries.lastIndex { $0.position == 0 } ?? 0
      entries.remove(at: last > 0 ? last : entries.count - 1)
    }
    save()
  }

  /// Keep what finds the file again after somebody moved it.
  func remember(_ bookmark: Data, of url: URL) {
    guard let index = entries.firstIndex(where: { $0.url == url }) else { return }
    entries[index].bookmark = bookmark
    save()
  }

  func rememberDelay(_ delay: TimeInterval, for track: String, in film: URL) {
    guard delay.isFinite, let index = entries.firstIndex(where: { $0.url == film }) else { return }
    var delays = entries[index].delays ?? [:]
    delays[track] = delay == 0 ? nil : delay
    entries[index].delays = delays.isEmpty ? nil : delays
    save()
  }

  func addMarker(_ name: String, at time: TimeInterval, to url: URL) {
    let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
    guard time.isFinite, time >= 0, !name.isEmpty,
      let index = entries.firstIndex(where: { $0.url == url })
    else { return }
    let marker = Marker(name: String(name.prefix(160)), time: time)
    entries[index].markers = ((entries[index].markers ?? []) + [marker]).sorted {
      $0.time < $1.time
    }
    save()
  }

  func removeMarker(_ marker: Marker, from url: URL) {
    guard let index = entries.firstIndex(where: { $0.url == url }) else { return }
    entries[index].markers?.removeAll { $0.id == marker.id }
    save()
  }

  /// The file of an entry has another address now.
  func move(_ entry: Entry, to url: URL) {
    guard entry.url != url, Self.canRemember(url), var updated = self[entry.url] else { return }
    let other = self[url]
    if let other, other.position > updated.position {
      updated.position = other.position
      updated.duration = other.duration
    }
    if let more = other?.markers {
      updated.markers = ((updated.markers ?? []) + more).sorted { $0.time < $1.time }
    }
    if let more = other?.delays {
      updated.delays = (updated.delays ?? [:]).merging(more) { own, _ in own }
    }
    updated.url = url
    updated.bookmark = other?.bookmark
    entries.removeAll { $0.url == url }
    if let index = entries.firstIndex(where: { $0.id == entry.id }) { entries[index] = updated }
    save()
  }

  /// Keep a place. Whoever saw only the first seconds or everything starts over next time.
  func keep(
    _ url: URL, position: TimeInterval, duration: TimeInterval, isSound: Bool = false
  ) {
    guard let index = entries.firstIndex(where: { $0.url == url }) else { return }
    let isWorth = PlaybackPosition.isWorthResuming(position, of: duration, isSound: isSound)
    var entry = entries[index]
    entry.duration = duration
    entry.position = isWorth ? position : 0
    // This comes every few seconds, also while the film stands still.
    guard entry != entries[index] else { return }
    entries[index] = entry
    save()
  }

  func remove(_ entry: Entry) {
    entries.removeAll { $0.id == entry.id }
    save()
  }

  func clear() {
    entries = []
    save()
  }

  /// The file of an entry, wherever it is now. Nil if it is gone. This can wait for a disk or
  /// a server, so it does not run on the main actor.
  @concurrent nonisolated static func locate(_ entry: Entry) async -> URL? {
    guard entry.url.isFileURL else { return entry.url }
    if FileManager.default.fileExists(atPath: entry.url.path) { return entry.url }
    var isStale = false
    guard let bookmark = entry.bookmark else { return nil }
    return try? URL(
      resolvingBookmarkData: bookmark, options: [.withoutUI, .withoutMounting],
      bookmarkDataIsStale: &isStale)
  }

  private func save() {
    saving?.cancel()
    saving = Task {
      // Several changes in a row need one write.
      try? await Task.sleep(for: .milliseconds(300))
      if !Task.isCancelled { await file.writeLater(entries, number: nextWrite()) }
    }
  }

  /// Write now, before the application ends.
  func write() {
    saving?.cancel()
    file.write(entries, number: nextWrite())
  }

  private func nextWrite() -> Int {
    writes += 1
    return writes
  }
}

/// The list on the disk. A film that plays does not wait for it.
private nonisolated final class HistoryFile: Sendable {
  private let url: URL
  /// The number of the last write.
  private let last = Mutex(0)

  init(_ url: URL) { self.url = url }

  @concurrent func writeLater(_ entries: [History.Entry], number: Int) async {
    write(entries, number: number)
  }

  /// One at a time, and never an older list over a newer one.
  func write(_ entries: [History.Entry], number: Int) {
    last.withLock { last in
      guard number > last else { return }
      last = number
      let folder = url.deletingLastPathComponent()
      try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
      try? JSONEncoder().encode(entries).write(to: url, options: .atomic)
    }
  }
}

extension URL {
  /// A file name for what belongs to this address.
  nonisolated var fingerprint: String {
    SHA256.hash(data: Data(absoluteString.utf8)).prefix(16)
      .map { String(format: "%02x", $0) }.joined()
  }
}
