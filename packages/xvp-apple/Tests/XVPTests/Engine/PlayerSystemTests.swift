import AVFoundation
import Testing

@testable import XVP

/// The player around a route. The system's own player stands in for the engine, which has
/// tests of its own.
@Suite(.serialized) @MainActor struct PlayerSystemTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private func wait(_ reason: String, seconds: Double = 10, until isTrue: () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while !isTrue() {
      guard ContinuousClock.now < deadline else { throw Stalled(description: reason) }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  private var system: PlaybackOptions {
    var options = PlaybackOptions()
    options.route = .system
    return options
  }

  private func stream(_ duration: Double = 6) async throws -> MediaServer {
    try await MediaServer(await StreamMaker(duration: duration).files())
  }

  private func address(_ server: MediaServer) -> URL { server.url.appending(path: "index.m3u8") }

  @Test func itOpensPlaysPausesAndSeeks() async throws {
    let server = try await stream()
    let player = Player()
    defer { player.close() }
    player.isMuted = true
    #expect(player.status == .idle && player.timeline == nil && player.currentTime == 0)
    try await player.open(address(server), options: system)
    #expect(player.activeRoute == .system)
    #expect(player.status == .paused && !player.isPlaying)
    #expect(player.classic != nil)
    #expect(abs((player.duration ?? 0) - 6) < 0.2)
    player.play()
    #expect(player.isPlaying)
    try await wait("plays") { player.clock.time > 0.5 }
    player.pause()
    #expect(!player.isPlaying)
    try await player.seek(to: 4)
    #expect(player.seekTarget == nil)
    #expect(abs(player.clock.time - 4) < 0.1)
    player.close()
    #expect(player.status == .idle && player.clock.time == 0 && player.surface == nil)
  }

  @Test func theLastOfManySeeksWins() async throws {
    let server = try await stream()
    let player = Player()
    defer { player.close() }
    player.skip(by: 10)
    #expect(player.seekTarget == nil, "Nothing is open.")
    try await player.open(address(server), options: system)
    for _ in 0..<3 { player.skip(by: 1) }
    #expect(player.seekTarget == 3)
    #expect(player.currentTime == 3)
    try await wait("arrives") { player.seekTarget == nil }
    #expect(abs(player.currentTime - 3) < 0.1)
    player.skip(by: -100)
    try await wait("stops at the start") { player.seekTarget == nil }
    #expect(player.currentTime < 0.1)
  }

  @Test func settingsStayBetweenSources() async throws {
    let server = try await stream(2)
    let player = Player()
    defer { player.close() }
    player.volume = 0.25
    player.rate = 9
    #expect(player.rate == 4)
    player.rate = .nan
    #expect(player.rate == 4)
    player.rate = 1.5
    try await player.open(address(server), options: system)
    #expect(player.classic?.volume == 0.25)
    #expect(player.classic?.preferredRate == 1.5)
    try await player.open(address(server), options: system)
    #expect(player.volume == 0.25 && player.rate == 1.5)
    #expect(player.classic?.volume == 0.25)
  }

  @Test func aCancelledOpenClosesAndANewerOneTakesOver() async throws {
    let slow = try await MediaServer { _ in .init(delay: .seconds(30)) }
    let server = try await stream(2)
    let player = Player()
    defer { player.close() }
    let opening = Task { try await player.open(self.address(slow), options: self.system) }
    try await wait("starts") { player.status == .loading }
    opening.cancel()
    await #expect(throws: PlaybackError.self) { try await opening.value }
    #expect(player.status == .idle)

    let first = Task { try await player.open(self.address(slow), options: self.system) }
    try await wait("starts again") { player.status == .loading }
    try await player.open(address(server), options: system)
    await #expect(throws: PlaybackError.self) { try await first.value }
    #expect(player.status == .paused)
  }

  @Test func subtitlesOfTheApplicationJoinTheOthers() async throws {
    let server = try await stream()
    let player = Player()
    defer { player.close() }
    try await player.open(address(server), options: system)
    let track = try await player.addSubtitles(
      Data("1\n00:00:01,000 --> 00:00:02,000\nHello\n\n".utf8), label: "Mine", language: "en")
    #expect(player.subtitleTracks.contains(track))
    // The system can show subtitles that it makes itself, if the viewer asked for them.
    player.selectedSubtitleTrack = nil
    #expect(player.selectedSubtitleTrack == nil)
    if let system = player.subtitleTracks.first(where: { $0 != track }) {
      player.selectedSubtitleTrack = system
      #expect(player.selectedSubtitleTrack == system)
    }
    player.selectedSubtitleTrack = track
    #expect(player.selectedSubtitleTrack == track && player.cues.isEmpty)
    try await player.seek(to: 1.5)
    #expect(player.cues.map(\.text) == ["Hello"])
    player.subtitleDelay = 2
    #expect(player.cues.isEmpty)
    player.subtitleDelay = 0
    player.selectedSubtitleTrack = nil
    #expect(player.cues.isEmpty && player.selectedSubtitleTrack == nil)
    await #expect(throws: PlaybackError.self) {
      try await player.addSubtitles(Data([0xFF, 0x00, 0xD8]), label: "Not text")
    }
  }

  @Test func aQueueGoesOnByItself() async throws {
    let server = try await stream(1)
    let items = (0..<3).map { _ in
      PlaybackQueue.Item(MediaSource(address(server)), options: system)
    }
    let queue = PlaybackQueue(items)
    defer { queue.player.close() }
    queue.player.isMuted = true
    #expect(queue.currentItem == nil && queue.hasNext && !queue.hasPrevious)
    #expect(try await queue.next())
    #expect(queue.currentIndex == 0)
    try await wait("goes on") { queue.currentIndex == 1 && queue.player.status == .playing }
    // Moving the one that plays does not disturb it.
    queue.items.swapAt(1, 2)
    #expect(queue.currentIndex == 2 && !queue.hasNext && queue.hasPrevious)
    try await wait("ends") { queue.player.status == .ended }
    #expect(try await !queue.next())
    queue.repetition = .all
    #expect(try await queue.next())
    #expect(queue.currentIndex == 0)
    queue.items.removeFirst()
    #expect(queue.currentItem == nil && queue.player.status == .idle)
  }

  @Test func aQueueCanStopAfterEachItem() async throws {
    let server = try await stream(1)
    let items = (0..<2).map { _ in
      PlaybackQueue.Item(MediaSource(address(server)), options: system)
    }
    let queue = PlaybackQueue(items)
    defer { queue.player.close() }
    queue.player.isMuted = true
    #expect(queue.advancesAutomatically)
    queue.advancesAutomatically = false
    #expect(try await queue.next())
    try await wait("ends") { queue.player.status == .ended }
    try await Task.sleep(for: .milliseconds(300))
    #expect(queue.currentIndex == 0 && queue.player.status == .ended && queue.hasNext)
    // Somebody who asked for the same item again gets it.
    queue.repetition = .one
    queue.player.play()
    try await wait("plays") { queue.player.currentTime > 0.5 }
    try await wait("repeats") { queue.player.currentTime < 0.4 && queue.player.isPlaying }
    #expect(queue.currentIndex == 0)
    queue.repetition = .off
    #expect(try await queue.next())
    #expect(queue.currentIndex == 1)
  }

  @Test func aSkipAtTheVeryEndMovesOnce() async throws {
    let server = try await stream(1)
    let items = (0..<3).map { _ in
      PlaybackQueue.Item(MediaSource(address(server)), options: system)
    }
    let queue = PlaybackQueue(items)
    defer { queue.player.close() }
    queue.player.isMuted = true
    #expect(try await queue.next())
    let deadline = ContinuousClock.now + .seconds(20)
    // The queue hears of the end a moment after everybody can see it.
    while queue.player.status != .ended, ContinuousClock.now < deadline { await Task.yield() }
    #expect(try await queue.next())
    #expect(queue.currentIndex == 1)
  }

  @Test func aPausedPictureCanBeCopied() async throws {
    let film = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = Player()
    defer { player.close() }
    try await player.open(film, options: system)
    try await player.seek(to: 0.5)
    let picture = try #require(await player.snapshot())
    #expect(CGSize(width: picture.width, height: picture.height) == player.pictureSize)
  }

  @Test func whatNobodyCanPlaySaysWhy() async throws {
    let server = try await MediaServer(["note.mp4": Data("This is not a film.".utf8)])
    let player = Player()
    await #expect(throws: PlaybackError.self) {
      try await player.open(server.url.appending(path: "note.mp4"), options: system)
    }
    guard case .failed = player.status else {
      Issue.record("\(player.status)")
      return
    }
    #expect(!player.isPlaying)
  }
}
