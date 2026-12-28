import AVFoundation
import MediaPlayer
import SwiftUI
import Synchronization
import Testing
import XVPBridge

@testable import XVP

/// What a player does when something is wrong with the source, the network or the device.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct PlayerTroubleTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private func wait(_ reason: String, seconds: Double = 10, until isTrue: () async -> Bool)
    async throws
  {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while await !isTrue() {
      guard ContinuousClock.now < deadline else { throw Stalled(description: reason) }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  private func options(_ route: PlaybackRoute) -> PlaybackOptions {
    var options = PlaybackOptions()
    options.route = route
    return options
  }

  private func clip() throws -> URL {
    try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
  }

  private func temporary(_ name: String) throws -> URL {
    let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    return folder.appending(path: name)
  }

  @Test func aPausedSeekWithoutAConnectionSaysSoAndTheNextOneTriesAgain() async throws {
    let isGone = Mutex(false)
    let server = try await MediaServer(await StreamMaker(duration: 90).files()) { _, response in
      guard isGone.withLock({ $0 }) else { return response }
      var response = response
      response.cut = 0
      return response
    }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(server.url.appending(path: "index.m3u8"), options: options(.engine))
    isGone.withLock { $0 = true }
    let error = await #expect(throws: PlaybackError.self) { try await player.seek(to: 80) }
    #expect(error?.reason == .network)
    #expect(player.status != .failed(error ?? .cancelled))
    #expect(abs(player.currentTime - 80) < 0.1)
    isGone.withLock { $0 = false }
    try await player.seek(to: 70)
    #expect(abs(player.currentTime - 70) < 0.1)
    player.play()
    try await wait("goes on") { player.currentTime > 70.3 }
  }

  @Test func statisticsTellWhatTheViewerWaitedFor() async throws {
    let server = try await MediaServer(await StreamMaker().files())
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    let url = server.url.appending(path: "index.m3u8")
    try await player.open(url, options: options(.engine))
    // Nobody waits while nobody wants to play.
    try await Task.sleep(for: .seconds(1))
    var statistics = await player.statistics()
    #expect(statistics.startDelay == nil && statistics.played == .zero)
    player.play()
    try await wait("plays") { player.currentTime > 1 }
    statistics = await player.statistics()
    #expect(try #require(statistics.startDelay) < .seconds(1))
    #expect(statistics.played > .seconds(0.7) && statistics.played < .seconds(3))
    #expect(statistics.reconnects == 0)
    #expect(statistics.videoDecoder != nil)
    // Another source begins from zero.
    try await player.open(url, options: options(.engine), autoplay: false)
    statistics = await player.statistics()
    #expect(statistics.startDelay == nil && statistics.played == .zero)
  }

  @Test func theProcessorDecodesWhatNoChipTakes() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let track = try #require(
      try await AVURLAsset(url: clip).loadTracks(withMediaType: .video).first)
    let format = try #require(try await track.load(.formatDescriptions).first)
    #expect(await PlaybackStatistics.VideoDecoder(of: format) == .software)
  }

  @Test func aSeekArrivesWhileNobodySeesThePicture() async throws {
    let server = try await MediaServer(await StreamMaker().files())
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(server.url.appending(path: "index.m3u8"), options: options(.engine))
    player.handle(.enteredBackground)
    let hasArrived = Mutex(false)
    let seek = Task {
      try await player.seek(to: 7)
      hasArrived.withLock { $0 = true }
    }
    try await wait("arrives") { hasArrived.withLock { $0 } }
    try await seek.value
    #expect(abs(player.currentTime - 7) < 0.1)
    player.play()
    try await wait("plays its sound") { player.currentTime > 7.3 }
    player.handle(.leftBackground)
    try await wait("goes on") { player.currentTime > 7.8 }
  }

  @Test func aPlayerGetsByWithLittleWhenTheMemoryIsLow() async throws {
    // Every second of this sound has 1.5 MB.
    let maker = StreamMaker(duration: 20, soundRate: 192_000, packsSound: false)
    let film = try temporary("Film.mov")
    defer { try? FileManager.default.removeItem(at: film.deletingLastPathComponent()) }
    try await maker.film(to: film)
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(film, options: options(.engine), autoplay: true)
    try await wait("loads") { await player.statistics().bufferedAhead > 7 }
    player.handle(.memoryChanged(isScarce: true))
    // With enough memory it never has less than six seconds of a film on this device.
    try await wait("has less") { await player.statistics().bufferedAhead < 5.5 }
    let place = player.currentTime
    try await wait("goes on") { player.currentTime > place + 1 }
    #expect(await player.statistics().bufferedAhead < 5.5)
    player.handle(.memoryChanged(isScarce: false))
    try await wait("loads again") { await player.statistics().bufferedAhead > 6 }
  }

  @Test func anotherDisplayChangesWhatIsLoaded() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(try clip(), options: options(.engine))
    let route = try #require(player.route as? EngineRoute)
    let isBright = AVPlayer.eligibleForHDRPlayback
    #expect(HighDynamicRange.isShown == isBright)
    // Nobody waits for the display on the main actor.
    #expect(route.preferences.showsHighDynamicRange == nil)
    player.handle(.displayChanged(showsHighDynamicRange: !isBright))
    #expect(route.preferences.showsHighDynamicRange == !isBright)
    // The system does not say what the new one can do, so the player asks.
    NotificationCenter.default.post(
      name: AVPlayer.eligibleForHDRPlaybackDidChangeNotification, object: nil)
    try await wait("asks") { route.preferences.showsHighDynamicRange == isBright }
  }

  @Test func playRetriesOnlyWhenAskedAndReturnsToTheSamePlace() async throws {
    let offline = Mutex(false)
    let server = try await MediaServer(await StreamMaker(duration: 16).files()) { _, response in
      offline.withLock { $0 } ? .status(404) : response
    }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    let url = server.url.appending(path: "index.m3u8")
    try await player.open(url, options: options(.engine))
    try await player.seek(to: 6)
    player.rate = 1.25
    let track = try await player.addSubtitles(
      Data("1\n00:00:05,000 --> 00:00:09,000\nHere\n\n".utf8), label: "Mine")
    player.selectedSubtitleTrack = track
    offline.withLock { $0 = true }
    player.receive(.status(.failed(PlaybackError(.network, "connection lost"))))
    let count = server.requests.count
    player.play()
    try await wait("tries again and reports the new failure", seconds: 4) {
      if case .failed(let error) = player.status { return error.reason == .refused(status: 404) }
      return false
    }
    #expect(server.requests.count > count)
    offline.withLock { $0 = false }
    player.play()
    try await wait("goes on from six seconds") {
      player.status == .playing && player.currentTime > 6.1
    }
    #expect(player.currentTime < 7)
    #expect(player.rate == 1.25 && player.activeRoute == .engine)
    #expect(player.selectedSubtitleTrack == track)
    #expect(player.cues.first?.text == "Here")
  }

  @Test func playReturnsToTheLiveEdgeAfterAFailure() async throws {
    var files = try await StreamMaker(duration: 60).files()
    for (name, data) in files where name.hasSuffix(".m3u8") {
      // Without its end, a list is that of a show.
      let list = String(decoding: data, as: UTF8.self)
      files[name] = Data(
        list.replacing("#EXT-X-PLAYLIST-TYPE:VOD\n", with: "")
          .replacing("#EXT-X-ENDLIST\n", with: "").utf8)
    }
    let offline = Mutex(false)
    let server = try await MediaServer(files) { _, response in
      offline.withLock { $0 } ? .status(404) : response
    }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    let url = server.url.appending(path: "index.m3u8")
    try await player.open(url, options: options(.engine))
    #expect(player.isLive)
    try await player.seek(to: 10)
    #expect(player.currentTime < 11)
    offline.withLock { $0 = true }
    player.receive(.status(.failed(PlaybackError(.network, "connection lost"))))
    // Whoever is too quick tries twice.
    player.play()
    try await wait("fails again") {
      if case .failed(let error) = player.status { return error.reason == .refused(status: 404) }
      return false
    }
    offline.withLock { $0 = false }
    player.play()
    try await wait("plays") { player.status == .playing }
    let edge = try #require(player.timeline).liveEdge
    #expect(abs(player.currentTime - edge) < 2)
  }

  @Test func afterAFailureNothingMovesUntilASourceOpens() async throws {
    let server = try await MediaServer { _ in .status(404) }
    let player = Player.undisturbed()
    defer { player.close() }
    let events = player.events
    await #expect(throws: PlaybackError.self) {
      try await player.open(server.url.appending(path: "index.m3u8"), options: options(.engine))
    }
    guard case .failed(let failure) = player.status else {
      throw Stalled(description: "\(player.status)")
    }
    #expect(!player.isPlaying && player.status == .failed(failure))
    let error = await #expect(throws: PlaybackError.self) { try await player.seek(to: 1) }
    #expect(error == failure)
    await #expect(throws: PlaybackError.self) { try await player.step(.forward) }
    let count = server.requests.count
    player.play()
    try await wait("the same source fails again") {
      server.requests.count > count && player.status == .failed(failure)
    }
    #expect(!player.isPlaying)
    try await player.open(clip(), options: options(.engine))
    #expect(player.status == .paused)
    // Whoever listens hears of the failure once per attempt.
    var failures = 0
    for await event in events {
      if case .statusChanged(.failed) = event { failures += 1 }
      if case .statusChanged(.paused) = event { break }
    }
    #expect(failures == 2)
  }

  @Test func aFileThatIsRenamedPlaysOn() async throws {
    let film = try temporary("film.mp4")
    let folder = film.deletingLastPathComponent()
    defer { try? FileManager.default.removeItem(at: folder) }
    try await Self.join(try clip(), times: 40, sound: false, into: film)
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(film, options: options(.engine))
    let length = try #require(player.duration)
    #expect(length > 30)
    try FileManager.default.moveItem(at: film, to: folder.appending(path: "other.mp4"))
    try await player.seek(to: length - 1)
    #expect(abs(player.currentTime - (length - 1)) < 0.1)
    player.play()
    try await wait("plays to the end") { player.status == .ended }
  }

  /// Interlaced H.264 in 4:2:2, which no decoder of the system takes. The engine finds out only
  /// from the first picture.
  @Test func aFilmThatTheSystemCannotDecodeFindsARoute() async throws {
    let camera = try #require(Bundle.module.url(forResource: "Camera", withExtension: "mov"))
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    let start = ContinuousClock.now
    try await player.open(camera, autoplay: true)
    try await wait("finds a route", seconds: 2) {
      player.activeRoute == .reader && player.status == .playing
    }
    #expect(ContinuousClock.now - start < .seconds(2))
    #expect(player.routeFailure?.reason == .unsupported)
    let theater = try Theater(player)
    defer { theater.close() }
    try await wait("plays on") { player.currentTime > 1 }
    #expect(await player.snapshot() != nil)
    try await wait("plays to the end") { player.status == .ended }
  }

  @Test func aFilmThatTheSystemCannotDecodeFailsAtOnceWithoutAnotherRoute() async throws {
    let camera = try #require(Bundle.module.url(forResource: "Camera", withExtension: "mov"))
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try? await player.open(camera, options: options(.engine), autoplay: true)
    try await wait("fails", seconds: 2) {
      if case .reconnecting = player.status { Issue.record("It tries again.") }
      if case .failed(let error) = player.status { return error.reason == .unsupported }
      return false
    }
  }

  /// The engine reads no film whose sound is made of many cuts. Another route has to.
  @Test func aFilmOfManyCutsFindsARoute() async throws {
    let film = try temporary("cuts.mp4")
    defer { try? FileManager.default.removeItem(at: film.deletingLastPathComponent()) }
    try await Self.join(try clip(), times: 3, sound: true, into: film)
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(film)
    #expect(player.activeRoute != .engine)
    #expect(abs((player.duration ?? 0) - 12) < 0.2)
    try await player.seek(to: 9)
    player.play()
    try await wait("plays") { player.currentTime > 9.3 }
  }

  /// Put a clip behind itself, without coding it again.
  private static func join(_ clip: URL, times: Int, sound: Bool, into url: URL) async throws {
    let film = AVMutableComposition()
    let asset = AVURLAsset(url: clip)
    let range = CMTimeRange(start: .zero, duration: try await asset.load(.duration))
    for kind in sound ? [AVMediaType.video, .audio] : [.video] {
      let source = try #require(try await asset.loadTracks(withMediaType: kind).first)
      let track = try #require(
        film.addMutableTrack(withMediaType: kind, preferredTrackID: kCMPersistentTrackID_Invalid))
      for index in 0..<times {
        let start = CMTimeMultiply(range.duration, multiplier: Int32(index))
        try track.insertTimeRange(range, of: source, at: start)
      }
    }
    let export = try #require(
      AVAssetExportSession(asset: film, presetName: AVAssetExportPresetPassthrough))
    try await export.export(to: url, as: .mp4)
  }

  @Test func aFileThatIsNotThereSaysSo() async throws {
    let player = Player.undisturbed()
    let error = await #expect(throws: PlaybackError.self) {
      try await player.open(temporary("gone.mp4"), options: options(.engine))
    }
    #expect(error?.reason == .missing)
  }

  @Test(arguments: [
    String.Encoding.utf8, .utf16, .utf16LittleEndian, .windowsCP1252,
  ]) func subtitlesInOlderEncodingsAreRead(_ encoding: String.Encoding) async throws {
    let line = "Où étiez-vous ? À la maison, déjà."
    let file = "1\n00:00:01,000 --> 00:00:02,000\n\(line)\n\n"
    var data = try #require(file.data(using: encoding))
    if encoding == .utf16LittleEndian { data = Data([0xFF, 0xFE]) + data }
    #expect(try await XVPCue.parse(data).map(\.text) == [line])
  }

  @Test func anAssetWithoutKeysPlays() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    try await player.open(MediaSource(AVURLAsset(url: clip())))
    #expect(player.activeRoute == .system && player.status == .paused)
  }

  @Test(arguments: [0.25, 3]) func theSystemPlaysAtEverySpeed(_ rate: Double) async throws {
    let server = try await MediaServer(await StreamMaker().files())
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(server.url.appending(path: "index.m3u8"), options: options(.system))
    player.rate = rate
    player.play()
    #expect(player.rate == rate)
    try await wait("plays") { player.classic?.output.rate == Float(rate) }
  }

  @Test func requestsOfTheApplicationNeverGoThroughAVPlayer() {
    let film = URL(string: "https://example.com/film.m3u8")!
    #expect(Player.routes(MediaSource(film), .init()).contains(.system))
    let source = MediaSource(film, headers: ["Authorization": "secret"])
    #expect(Player.routes(source, .init()) == [.engine, .reader])
    #expect(Player.routes(source, options(.system)) == [.system])
  }

  /// The engine leaves WMV to the reader, which sends requests of its own.
  @Test func theReaderAsksTheApplicationBeforeEachRequest() async throws {
    let film = try Data(
      contentsOf: #require(Bundle.module.url(forResource: "Old", withExtension: "wmv")))
    let elsewhere = try await MediaServer { .file(film, for: $0) }
    let target = elsewhere.url.appending(path: "film.wmv").absoluteString
    let server = try await MediaServer { request in
      guard request.path.hasSuffix("?signed"), request.headers["token"] == "secret" else {
        return .status(403)
      }
      return .status(302, headers: ["Location": target])
    }
    var source = MediaSource(server.url.appending(path: "film.wmv"))
    let purposes = Mutex<Set<RequestPurpose>>([])
    source.prepareRequest = { request, purpose in
      purposes.withLock { _ = $0.insert(purpose) }
      var request = request
      request.url?.append(queryItems: [URLQueryItem(name: "signed", value: nil)])
      request.setValue("secret", forHTTPHeaderField: "Token")
      return request
    }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(source, autoplay: true)
    #expect(player.activeRoute == .reader)
    try await wait("plays") { player.currentTime > 0.3 }
    #expect(purposes.withLock { $0 } == [.media])
    // What signs a request is for the server that the application chose.
    #expect(!elsewhere.requests.isEmpty)
    #expect(elsewhere.requests.allSatisfy { $0.headers["token"] == nil })
  }

  @Test func aSignatureThatNeverComesDoesNotHoldTheReader() async throws {
    let isAsked = Mutex(false)
    var source = MediaSource(URL(string: "http://127.0.0.1:9/live.ts")!)
    source.prepareRequest = { request, _ in
      isAsked.withLock { $0 = true }
      // Nothing cancels this.
      await withCheckedContinuation { done in
        DispatchQueue.global().asyncAfter(deadline: .now() + 20) { done.resume() }
      }
      return request
    }
    let player = Player.undisturbed()
    let opening = Task { try await player.open(source, options: options(.reader)) }
    try await wait("asks") { isAsked.withLock { $0 } }
    let worker = try #require(player.classic?.software?.worker)
    player.close()
    try await wait("ends", seconds: 2) { xvp_apple_v1_finished(worker) != 0 }
    await #expect(throws: PlaybackError.self) { try await opening.value }
  }

  @Test func aBroadcastGoesToTheReaderFirst() throws {
    let address = URL(string: "https://example.com/live/1.ts?token=1")!
    #expect(Player.routes(MediaSource(address), .init()) == [.reader, .engine, .system])
    let signed = MediaSource(address, headers: ["Authorization": "secret"])
    #expect(Player.routes(signed, .init()) == [.reader, .engine])
    #expect(Player.routes(MediaSource(address, kind: .stream), .init()).first == .engine)
    let film = URL(string: "https://example.com/film.mp4")!
    #expect(Player.routes(MediaSource(film), .init()) == [.engine, .reader, .system])
  }

  @Test func wishesThatNoRouteCanGrantAreAnError() async throws {
    var changed = PlaybackOptions()
    changed.processing.pitchSemitones = 2
    let asset = MediaSource(AVURLAsset(url: try clip()))
    #expect(Player.routes(asset, .init()) == [.system])
    #expect(Player.routes(MediaSource(try clip()), changed) == [.reader])
    let player = Player.undisturbed()
    defer { player.close() }
    for (source, options) in [(asset, options(.engine)), (asset, changed)] {
      let error = await #expect(throws: PlaybackError.self) {
        try await player.open(source, options: options)
      }
      #expect(error?.reason == .unsupported)
      #expect(player.status == .failed(try #require(error)))
    }
    changed.route = .engine
    #expect(Player.routes(MediaSource(try clip()), changed).isEmpty)
    // The next source plays.
    try await player.open(try clip())
    #expect(player.status == .paused)
  }

  @Test func theControlsOfTheSystemBelongToWhoPlaysLast() async throws {
    let (first, second) = (Player.undisturbed(), Player.undisturbed())
    defer {
      first.close()
      second.close()
    }
    for player in [first, second] {
      player.isMuted = true
      try await player.open(clip(), options: options(.engine))
      player.nowPlaying = NowPlaying(title: player === first ? "One" : "Two")
    }
    #expect(second.systemControls.isOwner)
    // What happens to the first one alone does not take them back.
    try await first.seek(to: 0.5)
    first.rate = 1.5
    #expect(second.systemControls.isOwner && !first.systemControls.isOwner)
    first.play()
    #expect(first.systemControls.isOwner)
    #expect(
      MPNowPlayingInfoCenter.default().nowPlayingInfo?[MPMediaItemPropertyTitle] as? String
        == "One")
  }

  @Test func theSystemKnowsWhatPlaysAndHowFarToSkip() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    try await player.open(clip(), options: options(.engine))
    player.nowPlaying = NowPlaying(title: "One")
    let info = MPNowPlayingInfoCenter.default().nowPlayingInfo
    #expect(
      info?[MPNowPlayingInfoPropertyMediaType] as? UInt == MPNowPlayingInfoMediaType.video.rawValue)
    let forward = MPRemoteCommandCenter.shared().skipForwardCommand
    #expect(forward.preferredIntervals == [10])
    player.skipInterval = 30
    #expect(forward.preferredIntervals == [30])
  }

  #if os(macOS)
    /// A slider in SwiftUI ends the application if its step is longer than its range.
    @Test func aShortSourceHasATimeline() async throws {
      let player = Player.undisturbed()
      defer { player.close() }
      try await player.open(clip(), options: options(.engine))
      #expect(try #require(player.duration) < 10)
      let view = NSHostingView(rootView: PlayerView(player))
      view.frame = CGRect(x: 0, y: 0, width: 640, height: 360)
      for _ in 0..<10 {
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        try await Task.sleep(for: .milliseconds(20))
      }
      #expect(view.fittingSize.width >= 0)
    }

    /// The buttons do nothing after a failure, so the reason takes their place.
    @Test func theControlsSayWhyNothingPlays() async throws {
      let player = Player.undisturbed()
      defer { player.close() }
      let view = NSHostingView(
        rootView: PlayerView(player).environment(\.accessibilityEnabled, true)
          .frame(width: 640, height: 360))
      let window = NSPanel(
        contentRect: CGRect(x: 0, y: 0, width: 640, height: 360),
        styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = view
      defer { window.close() }
      // AppKit keeps a text as the value, and the name of a button as the label.
      func isIn(_ parent: AnyObject, _ role: NSAccessibility.Role, _ text: String) -> Bool {
        (parent.accessibilityChildren?() ?? []).contains { child in
          let node = child as AnyObject
          let value = (child as? NSObject)?.value(forKey: "accessibilityValue") as? String
          return node.accessibilityRole?() == role
            && (node.accessibilityLabel?() == text || value == text) || isIn(node, role, text)
        }
      }
      func has(_ role: NSAccessibility.Role, _ text: String) -> Bool {
        view.layoutSubtreeIfNeeded()
        return isIn(view, role, text)
      }
      try await player.open(clip(), options: options(.engine))
      try await wait("shows its buttons") { has(.button, "Play") }
      let missing = try temporary("missing.mp4")
      let error = await #expect(throws: PlaybackError.self) { try await player.open(missing) }
      let reason = try #require(error?.localizedDescription)
      try await wait("says the reason") { has(.staticText, reason) }
      #expect(!has(.button, "Play"))
      try await player.open(clip(), options: options(.engine))
      try await wait("shows its buttons again") {
        has(.button, "Play") && !has(.staticText, reason)
      }
    }
  #endif
}
