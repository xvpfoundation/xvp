import Foundation
import Observation
import XVPBridge

/// A queue owns its player. Automatic advance only follows a natural end.
@MainActor @Observable public final class XVPQueue {
  /// An address in a queue, and how to play it.
  public struct Item: Sendable, Identifiable {
    /// Tells an item from every other one, also if both have the same address.
    public let id = UUID()
    /// What to play.
    public let url: URL
    /// A name to show. It can be empty.
    public let title: String
    /// How to play it.
    public let options: XVPOptions
    public init(_ url: URL, options: XVPOptions = .init()) {
      self.init(url, title: "", options: options)
    }
    public init(_ url: URL, title: String, options: XVPOptions = .init()) {
      self.title = title
      self.url = url
      self.options = options
    }
  }

  private struct Entry: Decodable, Sendable {
    let title: String
    let url: URL
    let inherit: Bool
  }

  /// Resolve a bounded UTF-8 M3U or PLS list without opening any of its media.
  /// Custom request headers stay on the original HTTP origin.
  @concurrent public static func playlist(_ url: URL, options: XVPOptions = .init()) async throws
    -> [Item]
  {
    var settings = options
    settings.playlistOnly = true
    let entries: [Entry] = try await XVPMedia.probe(url, options: settings) { _ in
      throw XVPError.invalidSource
    }
    return entries.map { entry in
      var scoped = options
      if !entry.inherit { scoped.headers = [:] }
      return Item(entry.url, title: entry.title, options: scoped)
    }
  }

  /// Plays the items. Show it in an ``XVPPlayerView``.
  public let player = XVPPlayer()
  /// Everything in the queue, in the order in which it plays.
  public private(set) var items: [Item]
  /// Where the active item is in ``items``. Nil if there is none.
  public private(set) var index: Int?
  /// Automatic behavior at a natural end. Explicit navigation ignores repeat-one.
  public enum RepeatMode: Sendable {
    /// Play the next item, and stop after the last one.
    case off
    /// Play the same item again.
    case one
    /// Play the next item, and start over after the last one.
    case all
  }
  /// What follows the end of an item. ``RepeatMode/off`` unless you say something else.
  public var repeatMode: RepeatMode = .off
  /// Convenience switch for wrapping at either end of the list.
  public var repeats: Bool {
    get { repeatMode == .all }
    set { repeatMode = newValue ? .all : .off }
  }
  @ObservationIgnored private var listener: Task<Void, Never>?
  public init(_ items: [Item] = []) {
    self.items = items
    let stream = player.events()
    listener = Task { [weak self] in
      for await event in stream {
        guard event.kind == .finished(.ended), let self, self.player.state == .ended,
          let next = self.destination(0)
        else { continue }
        if self.repeatMode == .one {
          self.player.play()
          continue
        }
        do { try await self.play(at: next) } catch {
          if Task.isCancelled { return }
        }
      }
    }
  }
  isolated deinit { listener?.cancel() }
  /// Add an item at the end. This does not change what plays.
  public func append(_ item: Item) { items.append(item) }
  /// Moving an entry preserves the identity and playback of the active item.
  public func move(from source: Int, to destination: Int) throws {
    guard items.indices.contains(source), items.indices.contains(destination) else {
      throw XVPError.invalidSource
    }
    let item = items.remove(at: source)
    items.insert(item, at: destination)
    if let index {
      if index == source {
        self.index = destination
      } else if source < index && index <= destination {
        self.index = index - 1
      } else if destination <= index && index < source {
        self.index = index + 1
      }
    }
  }

  /// Removing the active entry stops playback without starting another item.
  @discardableResult public func remove(at position: Int) throws -> Item {
    guard items.indices.contains(position) else { throw XVPError.invalidSource }
    if let index {
      if position == index {
        player.close()
        self.index = nil
      } else if position < index {
        self.index = index - 1
      }
    }
    return items.remove(at: position)
  }

  private func destination(_ direction: Int32) -> Int? {
    guard let index else { return direction == 1 && !items.isEmpty ? 0 : nil }
    let mode: Int32 =
      switch repeatMode {
      case .off: 0
      case .one: 1
      case .all: 2
      }
    let target = xvp_apple_v1_queue_destination(items.count, index, direction, mode)
    return target >= 0 ? target : nil
  }

  /// Play the next item, or the first one if none is active. False if there is none.
  @discardableResult public func next() async throws -> Bool {
    guard let next = destination(1) else { return false }
    try await play(at: next)
    return true
  }

  /// Play the item before this one. False if there is none.
  @discardableResult public func previous() async throws -> Bool {
    guard let previous = destination(-1) else { return false }
    try await play(at: previous)
    return true
  }

  /// Randomize upcoming entries, preserving the active item and its history.
  public func shuffle() {
    var random = SystemRandomNumberGenerator()
    shuffle(using: &random)
  }

  func shuffle(using random: inout some RandomNumberGenerator) {
    let start = (index ?? -1) + 1
    items[start...].shuffle(using: &random)
  }

  private struct Archive: Codable {
    let version: Int
    let order: [UUID]
    let selected: Int?
    let mode: Mode
    enum Mode: String, Codable { case off, one, all }
  }

  /// The app maps entry IDs to stable IDs in its own library. Only those
  /// opaque IDs, the selection and repeat mode are saved. No URLs or options.
  public func archive(libraryIDs: [UUID: UUID]) throws -> Data {
    guard items.count <= 4096 else { throw XVPError.invalidSource }
    let order = try items.map { item in
      guard let id = libraryIDs[item.id] else { throw XVPError.invalidSource }
      return id
    }
    let mode: Archive.Mode =
      switch repeatMode {
      case .off: .off
      case .one: .one
      case .all: .all
      }
    return try JSONEncoder().encode(Archive(version: 1, order: order, selected: index, mode: mode))
  }

  /// Resolve only against the current authorized library. Restoration opens
  /// no media. Start the selected entry explicitly when ready.
  public static func restore(_ data: Data, library: [UUID: Item]) throws
    -> (queue: XVPQueue, selectedIndex: Int?)
  {
    guard data.count <= 192 * 1024,
      let archive = try? JSONDecoder().decode(Archive.self, from: data),
      archive.version == 1, archive.order.count <= 4096,
      archive.selected.map({ archive.order.indices.contains($0) }) ?? true
    else { throw XVPError.invalidSource }
    let items = try archive.order.map { id in
      guard let item = library[id] else { throw XVPError.invalidSource }
      return Item(item.url, title: item.title, options: item.options)
    }
    let queue = XVPQueue(items)
    queue.repeatMode =
      switch archive.mode {
      case .off: .off
      case .one: .one
      case .all: .all
      }
    return (queue, archive.selected)
  }

  /// Close the player and empty the queue.
  public func removeAll() {
    player.close()
    items.removeAll()
    index = nil
  }
  /// Play the item at this place in ``items``, and come back once it is ready.
  ///
  /// - Throws: ``XVPError/invalidSource`` if there is no such place, or what opening the item
  ///   throws.
  public func play(at index: Int) async throws {
    guard items.indices.contains(index) else { throw XVPError.invalidSource }
    let item = items[index]
    try await player.begin(
      .url(item.url), autoplay: true, decoding: .automatic, options: item.options
    ) {
      self.index = index
    }
  }
}
