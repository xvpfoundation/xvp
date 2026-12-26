import Foundation
import Observation
import XVPBridge

/// Plays sources one after the other.
///
/// The next item loads in the last seconds of the one before, and follows it without a gap.
/// This needs ``PlaybackRoute/engine`` for both. Otherwise there is a short pause, as there is
/// before a live stream. The status of the player stays the same when nothing comes between two
/// items, so watch ``currentItem`` to know what plays.
@MainActor @Observable
public final class PlaybackQueue {
  /// A source in a queue, and how to play it.
  public struct Item: Identifiable, Sendable {
    /// Tells an item from every other one, also if both have the same source.
    public let id = UUID()
    /// What to play. A change counts from the next time that the item plays.
    public var source: MediaSource { didSet { version = UUID() } }
    /// How to play it. A change counts from the next time that the item plays.
    public var options: PlaybackOptions { didSet { version = UUID() } }
    /// What the system shows while this item plays.
    public var nowPlaying: NowPlaying?
    /// Changes with everything that matters to the player.
    private(set) var version = UUID()

    public init(
      _ source: MediaSource, options: PlaybackOptions = .init(), nowPlaying: NowPlaying? = nil
    ) {
      self.source = source
      self.options = options
      self.nowPlaying = nowPlaying
    }

    public init(_ url: URL, title: String? = nil) {
      self.init(MediaSource(url), nowPlaying: title.map { NowPlaying(title: $0) })
    }
  }

  /// What follows the end of an item.
  public enum Repetition: Sendable, Hashable, CaseIterable {
    /// Play the next item, and stop after the last one.
    case off
    /// Play the same item again.
    case one
    /// Play the next item, and start over after the last one.
    case all
  }

  /// Plays the items. Show it in a ``PlayerView``.
  public let player: Player
  /// Everything in the queue, in the order in which it plays. Change it at any time.
  public var items: [Item] {
    didSet {
      if let current, !items.contains(where: { $0.id == current }) {
        self.current = nil
        player.close()
      }
      player.systemControls.updateNeighbors()
      prepareNext()
    }
  }
  /// What follows the end of an item. ``Repetition/off`` unless you say something else.
  public var repetition = Repetition.off {
    didSet {
      player.systemControls.updateNeighbors()
      prepareNext()
    }
  }
  /// Play the next item at the end of one. If this is false, the queue stops there, and
  /// ``next()`` goes on. ``Repetition/one`` repeats an item all the same.
  public var advancesAutomatically = true {
    didSet { if advancesAutomatically != oldValue { prepareNext() } }
  }
  private var current: Item.ID? {
    didSet { if current != oldValue { player.tell(.itemChanged(current)) } }
  }
  /// The version of the item that the player has.
  @ObservationIgnored private var opened: UUID?
  @ObservationIgnored private var listener: Task<Void, Never>?

  public init(_ items: [Item] = [], player: Player = Player()) {
    self.items = items
    self.player = player
    let events = player.events
    listener = Task { [weak self] in
      for await event in events where event == .statusChanged(.ended) { self?.advance() }
    }
    player.onEnding = { [weak self] in self?.prepareNext() }
    player.onFollowing = { [weak self] in self?.followed($0) }
    player.systemControls.skipsToNext = { [weak self] in self?.start { try await $0.next() } }
    player.systemControls.skipsToPrevious = { [weak self] in
      self?.start { try await $0.previous() }
    }
    player.systemControls.neighbors = { [weak self] in
      (self?.hasPrevious ?? false, self?.hasNext ?? false)
    }
  }

  isolated deinit { listener?.cancel() }

  /// The item that is open.
  public var currentItem: Item? { currentIndex.map { items[$0] } }
  /// Where ``currentItem`` is in ``items``. Nil if none is open.
  public var currentIndex: Int? { items.firstIndex { $0.id == current } }
  /// Whether ``next()`` has an item to play.
  public var hasNext: Bool { destination(1) != nil }
  /// Whether ``previous()`` has an item to play.
  public var hasPrevious: Bool { destination(-1) != nil }

  /// Play an item of the queue.
  public func play(_ id: Item.ID) async throws(PlaybackError) {
    guard let item = items.first(where: { $0.id == id }) else {
      throw PlaybackError(.invalidSource, "This item is not in the queue.")
    }
    current = id
    opened = item.version
    player.nowPlaying = item.nowPlaying
    if try await player.skip(to: item) { return }
    try await player.open(item.source, options: item.options, autoplay: true)
  }

  /// Play the next item, or the first one if nothing played yet. False if there is none.
  @discardableResult public func next() async throws(PlaybackError) -> Bool { try await go(1) }

  /// Play the item before this one. False if there is none.
  @discardableResult public func previous() async throws(PlaybackError) -> Bool {
    try await go(-1)
  }

  /// Put everything after the current item in a random order.
  public func shuffle() { items[((currentIndex ?? -1) + 1)...].shuffle() }

  private func go(_ direction: Int32) async throws(PlaybackError) -> Bool {
    guard let index = destination(direction) else { return false }
    try await play(items[index].id)
    return true
  }

  /// In the last seconds of an item, let the player load what follows by itself.
  private func prepareNext() {
    guard player.isEnding else { return }
    let item = following
    // An item that changed is another one for the player.
    let repeats = item?.version == opened
    // A short clip that repeats would load again and again, and its beginning can still be here.
    let isWorthIt = !repeats || item?.source.isNearby == true
    player.prepare(isWorthIt ? item : nil, repeats: repeats)
  }

  /// What comes by itself after the current item.
  private var following: Item? {
    let index = repetition == .one ? currentIndex : advancesAutomatically ? destination(0) : nil
    return index.map { items[$0] }
  }

  /// The next item followed without a gap.
  private func followed(_ item: Item) {
    opened = item.version
    // Somebody can change the queue while the word about this is on its way.
    if let following, following.version != item.version {
      return start { [current] in if $0.current == current { try await $0.play(following.id) } }
    }
    guard items.contains(where: { $0.id == item.id }) else {
      current = nil
      return player.close()
    }
    // The system keeps what it shows of an item that repeats.
    if item.id != current {
      current = item.id
      player.nowPlaying = currentItem?.nowPlaying
    }
    player.systemControls.updateNeighbors()
    prepareNext()
  }

  /// This arrives a moment after the end, and somebody may have chosen another item since.
  private func advance() {
    guard isOver, let following else { return }
    // Whoever hears an item again begins at its start, and not where it was opened.
    if following.version == opened { return player.play() }
    start { if $0.isOver { try await $0.play(following.id) } }
  }

  /// Whoever went back from the end plays already.
  private var isOver: Bool { player.status == .ended && !player.isPlaying }

  /// A failure is on the player already, where a view shows it.
  private func start(_ work: @escaping @MainActor (PlaybackQueue) async throws -> Void) {
    Task { [weak self] in
      if let self { try? await work(self) }
    }
  }

  /// Rust knows the rules, which are the same on every platform.
  private func destination(_ direction: Int32) -> Int? {
    guard let index = currentIndex else { return direction == 1 && !items.isEmpty ? 0 : nil }
    let mode: Int32 =
      switch repetition {
      case .off: 0
      case .one: 1
      case .all: 2
      }
    let target = xvp_apple_v1_queue_destination(items.count, index, direction, mode)
    return target >= 0 ? target : nil
  }
}
