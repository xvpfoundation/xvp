import Foundation
import Testing

@testable import XVP

/// A television that takes the picture over AirPlay. The one here is made up: the tests say
/// that the sound goes to a receiver, and that AVPlayer shows its picture there. Everything
/// else is real.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct ExternalPictureTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private func wait(_ reason: String, until isTrue: () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(15)
    while !isTrue() {
      guard ContinuousClock.now < deadline else { throw Stalled(description: reason) }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  private var options: PlaybackOptions {
    var options = PlaybackOptions()
    options.playsVideoOverAirPlay = true
    options.subtitleLanguages = []
    return options
  }

  private func playing(_ source: MediaSource, _ options: PlaybackOptions) async throws -> Player {
    let player = Player.undisturbed()
    player.isMuted = true
    try await player.open(source, options: options, autoplay: true)
    #expect(player.activeRoute == .engine)
    try await wait("plays") { player.currentTime > 0.3 }
    return player
  }

  private func clip() throws -> MediaSource {
    MediaSource(try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4")))
  }

  /// A stream that gets another segment every two seconds.
  private func broadcast() async throws -> MediaServer {
    let files = try await StreamMaker(duration: 40).files()
    let start = ContinuousClock.now
    return try await MediaServer { request in
      let name = String(request.path.dropFirst())
      guard let file = files[name] else { return .status(404) }
      guard name.contains("/"), name.hasSuffix(".m3u8") else { return .file(file, for: request) }
      let list = String(decoding: file, as: UTF8.self)
        .replacing("#EXT-X-PLAYLIST-TYPE:VOD\n", with: "").replacing("#EXT-X-ENDLIST\n", with: "")
      let count = 6 + Int((ContinuousClock.now - start) / .seconds(2))
      let parts = list.components(separatedBy: "#EXTINF")
      let body = Data(parts.prefix(1 + count).joined(separator: "#EXTINF").utf8)
      return MediaServer.Response(
        headers: ["Content-Type": "application/vnd.apple.mpegurl"], body: body)
    }
  }

  /// The system repeats what it knows at first, so this insists.
  private func show(_ player: Player) async throws {
    try await wait("the television") {
      player.handover?.route.player.isVideoPlayingExternally = true
      return player.activeRoute == .system
    }
  }

  @Test func aTelevisionTakesThePictureAndGivesItBack() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 20).files())
    let address = server.url.appending(path: "index.m3u8")
    let player = try await playing(MediaSource(address), options)
    defer { player.close() }
    player.handle(.outputChanged(airPlay: "television"))
    #expect(player.handover?.route.kind == .system)
    // The film goes on here until then.
    #expect(player.activeRoute == .engine && !player.isPlayingExternally)
    let before = player.currentTime
    try await show(player)
    #expect(player.isPlayingExternally && player.isPlaying)
    #expect(abs(player.currentTime - before) < 5)
    let there = player.currentTime
    try await wait("plays there") { player.status == .playing && player.currentTime > there + 0.3 }

    // It says so between two moments, and means nothing by it.
    player.classic?.isVideoPlayingExternally = false
    try await Task.sleep(for: .milliseconds(200))
    player.classic?.isVideoPlayingExternally = true
    try await Task.sleep(for: .milliseconds(1_200))
    #expect(player.activeRoute == .system)

    let last = player.currentTime
    player.classic?.isVideoPlayingExternally = false
    try await wait("the engine") { player.activeRoute == .engine && player.status == .playing }
    #expect(abs(player.currentTime - last) < 3 && player.isPlaying)
    // The receiver still has the sound. That is no reason to begin again.
    #expect(player.handover == nil && !player.isPlayingExternally)
  }

  @Test func thePictureOfTheLastFilmDoesNotDisturbTheNextOne() async throws {
    let player = try await playing(clip(), options)
    defer { player.close() }
    player.handle(.outputChanged(airPlay: "television"))
    try await show(player)
    player.classic?.isVideoPlayingExternally = false
    // The engine is about to go on with the first film.
    try await Task.sleep(for: .milliseconds(500))
    #expect(player.activeRoute == .system)
    player.handle(.outputChanged(airPlay: nil))
    let server = try await MediaServer(await StreamMaker(duration: 20).files())
    try await player.open(
      server.url.appending(path: "index.m3u8"), options: options, autoplay: true)
    try await Task.sleep(for: .milliseconds(1_200))
    #expect(player.activeRoute == .engine && player.currentTime > 0.5)
  }

  /// The moment is over while the main thread is busy, right before another film opens.
  @Test func theNextFilmBeginsWithItsFirstRoute() async throws {
    let player = try await playing(clip(), options)
    defer { player.close() }
    player.handle(.outputChanged(airPlay: "television"))
    try await show(player)
    player.classic?.isVideoPlayingExternally = false
    player.handle(.outputChanged(airPlay: nil))
    try await Task.sleep(for: .milliseconds(900))
    func work() { Thread.sleep(forTimeInterval: 0.2) }
    work()
    try await player.open(clip(), options: options, autoplay: true)
    try await wait("plays") { player.currentTime > 0.3 }
    #expect(player.activeRoute == .engine && player.routeFailure == nil)
  }

  /// The two players count such a stream in different ways.
  @Test func aLiveStreamStaysAtItsEdge() async throws {
    let server = try await broadcast()
    let address = server.url.appending(path: "index.m3u8")
    let player = try await playing(MediaSource(address), options)
    defer { player.close() }
    #expect(player.isLive)
    player.handle(.outputChanged(airPlay: "television"))
    try await show(player)
    #expect(player.isLive && player.isPlayingExternally && player.isPlaying)
    try await wait("plays there") { player.status == .playing }
    player.classic?.isVideoPlayingExternally = false
    try await wait("the engine") { player.activeRoute == .engine }
    #expect(player.isPlaying)
  }

  @Test func aSpeakerDoesNotTakeThePicture() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 20).files())
    let address = server.url.appending(path: "index.m3u8")
    let player = try await playing(MediaSource(address), options)
    defer { player.close() }
    player.handle(.outputChanged(airPlay: "speaker"))
    #expect(player.handover != nil)
    try await wait("gives up") { player.handover == nil }
    #expect(player.activeRoute == .engine && player.status == .playing)
    // It asks once, and the equalizer still works.
    player.handle(.outputChanged(airPlay: "speaker"))
    #expect(player.handover == nil && player.canDelayAudio)
    player.handle(.outputChanged(airPlay: "television"))
    #expect(player.handover != nil)
  }

  @Test(arguments: [true, false])
  func anEqualizerWaitsUntilTheReceiverIsASpeaker(aac: Bool) async throws {
    let name = "speaker-\(UUID())" + (aac ? ".mp4" : ".mov")
    let film = URL.temporaryDirectory.appending(path: name)
    defer { try? FileManager.default.removeItem(at: film) }
    try await StreamMaker(duration: 20, packsSound: aac).film(sounds: ["eng"], to: film)
    let player = try await playing(MediaSource(film), options)
    defer { player.close() }
    player.handle(.outputChanged(airPlay: "speaker"))
    player.equalizer = .bass
    #expect(player.handover?.route.kind == .system && player.activeRoute == .engine)
    try await wait("the speaker") {
      player.handover == nil && player.activeRoute == (aac ? .engine : .reader)
    }
    #expect(player.isPlaying && player.canChangeSound)
  }

  @Test func aFilmGoesToATelevisionOnlyWhileItPlays() async throws {
    let player = try await playing(clip(), options)
    defer { player.close() }
    player.pause()
    try await wait("paused") { player.status == .paused }
    player.handle(.outputChanged(airPlay: "television"))
    #expect(player.handover == nil)
    player.play()
    try await wait("asks") { player.handover != nil }
    try await show(player)
    #expect(player.isPlayingExternally)
  }

  @Test func itStaysHereUnlessTheApplicationAndTheSourceAgree() async throws {
    let source = try clip()
    let film = try Data(contentsOf: #require(source.url))
    let bytes = MediaSource(
      ByteSource(length: UInt64(film.count)) { offset, count in
        film.dropFirst(Int(offset)).prefix(count)
      })
    var signed = source
    signed.headers = ["Authorization": "token"]
    var engine = options
    engine.route = .engine
    for (source, options, may) in [
      (source, options, true), (source, PlaybackOptions(), false), (source, engine, false),
      (signed, options, false), (bytes, options, false),
    ] {
      let player = try await playing(source, options)
      defer { player.close() }
      #expect(player.mayGoToTelevision == may)
      player.handle(.outputChanged(airPlay: "television"))
      #expect((player.handover != nil) == may)
    }
  }

  @Test func aFilmWithAnEqualizerStaysHere() async throws {
    let player = try await playing(clip(), options)
    defer { player.close() }
    player.equalizer = .bass
    player.handle(.outputChanged(airPlay: "television"))
    #expect(player.handover?.route.kind != .system)
  }
}
