import AVFoundation
import Synchronization
import Testing
import VideoToolbox

@testable import XVP

/// Plays real streams from a real server on the renderers of this machine.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct PlayerEngineTests {
  private struct Stalled: Error, CustomStringConvertible {
    let description: String
  }

  private func wait(
    _ player: Player, _ reason: String, seconds: Double = 10, until isTrue: () -> Bool
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while !isTrue() {
      if case .failed(let error) = player.status { throw error }
      guard ContinuousClock.now < deadline else {
        throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime)")
      }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  /// The gray level in the middle of the picture on the screen.
  private func level(_ player: Player) throws -> UInt8 {
    guard case .samples(let layer) = player.route?.surface else {
      throw Stalled(description: "No layer.")
    }
    return try Self.gray(layer)
  }

  static func picture(_ layer: AVSampleBufferDisplayLayer) throws -> CVPixelBuffer {
    guard let shown = layer.sampleBufferRenderer.displayedPixelBuffer() else {
      throw Stalled(description: "No picture.")
    }
    // The screen has a layout of its own that only the system reads.
    var plain: CVPixelBuffer?
    CVPixelBufferCreate(
      nil, CVPixelBufferGetWidth(shown), CVPixelBufferGetHeight(shown),
      kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, nil, &plain)
    var session: VTPixelTransferSession?
    VTPixelTransferSessionCreate(allocator: nil, pixelTransferSessionOut: &session)
    let buffer = try #require(plain)
    #expect(
      VTPixelTransferSessionTransferImage(try #require(session), from: shown, to: buffer) == 0)
    return buffer
  }

  static func gray(_ layer: AVSampleBufferDisplayLayer) throws -> UInt8 {
    let buffer = try picture(layer)
    CVPixelBufferLockBaseAddress(buffer, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
    let base = try #require(CVPixelBufferGetBaseAddressOfPlane(buffer, 0))
    let row = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
    let at = CVPixelBufferGetHeight(buffer) / 2 * row + CVPixelBufferGetWidth(buffer) / 2
    return base.load(fromByteOffset: at, as: UInt8.self)
  }

  private func expectPicture(of time: Double, _ player: Player) async throws {
    let expected = Int(StreamMaker.level(at: time))
    var shown = -1
    for _ in 0..<100 {
      shown = (try? Int(level(player))) ?? -1
      if shown == expected { return }
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(shown == expected, "The picture at \(time)")
  }

  /// Some pictures refer to a later one, so the decoder gets that before them.
  @Test func eachPictureOfAPausedVideoIsShownWhateverItRefersTo() async throws {
    let files = try await StreamMaker(frameRate: 4).files()
    let server = try await MediaServer(files)
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    let theater = try Theater(player)
    defer { theater.close() }
    try await expectPicture(of: 0, player)
    for start in 9...16 {
      let time = Double(start) / 4 + 0.05
      try await player.seek(to: time)
      try await expectPicture(of: time, player)
      for count in 1...4 {
        let next = try #require(try await player.step(.forward))
        #expect(abs(next - Double(start + count) / 4) < 0.002)
        try await expectPicture(of: next, player)
      }
      for count in [3, 2] {
        let before = try #require(try await player.step(.backward))
        // Before a key picture, the time can be anywhere in the picture.
        #expect(Int(before * 4 + 0.01) == start + count)
        try await expectPicture(of: before, player)
      }
    }
  }

  /// In many files the sound begins a moment before the picture.
  @Test(arguments: [0.021, 0.08]) func aFirstPictureThatIsLateIsShown(delay: Double) async throws {
    let server = try await MediaServer(await StreamMaker(duration: 4, delay: delay).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    let theater = try Theater(player)
    defer { theater.close() }
    try await expectPicture(of: delay, player)
    #expect(player.currentTime < delay)
    player.play()
    try await wait(player, "plays") { player.currentTime > 1 }
  }

  private func open(
    _ server: MediaServer, _ player: Player, options: PlaybackOptions = .init()
  ) async throws {
    var options = options
    options.route = .engine
    player.isMuted = true
    try await player.open(server.url.appending(path: "index.m3u8"), options: options)
  }

  @Test func aStreamOpensPlaysAndEnds() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 4).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    #expect(player.status == .paused)
    #expect(player.activeRoute == .engine)
    #expect(abs((player.duration ?? 0) - 4) < 0.1)
    #expect(!player.isLive && !player.isPlaying)
    let theater = try Theater(player)
    defer { theater.close() }
    try await expectPicture(of: 0, player)
    player.play()
    try await wait(player, "plays") { player.currentTime > 1 }
    #expect(player.status == .playing)
    #expect(player.clock.time > 0.8)
    try await wait(player, "ends") { player.status == .ended }
    #expect(!player.isPlaying)
    #expect(abs(player.currentTime - 4) < 0.2)
    player.play()
    try await wait(player, "starts over") {
      player.status == .playing && player.currentTime < 2
    }
  }

  @Test func whoeverGoesBackFromTheEndPlaysFromThere() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 4).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    try await player.seek(to: 3.8)
    player.play()
    try await wait(player, "ends") { player.status == .ended }
    // As a button does it, which does not wait.
    let go: () -> Void = {
      player.seek(to: 2)
      player.play()
    }
    go()
    try await wait(player, "plays") { player.status == .playing && player.seekTarget == nil }
    #expect(player.currentTime >= 2)
  }

  @Test(arguments: [1.0...1.6, 3.2...9.0])
  func aSectionPlaysAgainAndAgain(_ section: ClosedRange<TimeInterval>) async throws {
    let server = try await MediaServer(await StreamMaker(duration: 4).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    player.repeatedSection = 1...1.01
    #expect(player.repeatedSection == nil)
    player.repeatedSection = section
    try await player.seek(to: section.lowerBound)
    player.play()
    var latest = 0.0
    for _ in 0..<2 {
      try await wait(player, "nears the end") { player.currentTime > section.lowerBound + 0.4 }
      try await wait(player, "comes back") {
        if player.seekTarget == nil { latest = max(latest, player.currentTime) }
        return player.currentTime < section.lowerBound + 0.2
      }
    }
    #expect(latest <= min(section.upperBound, 4) + 0.05)
    #expect(player.isPlaying)
    try await wait(player, "goes on") { player.status == .playing }
    player.repeatedSection = nil
    try await wait(player, "ends") { player.status == .ended }
    #expect(!player.isPlaying)
  }

  /// The system leaves a clock standing now and then that was stopped a moment before.
  @Test func aClockThatDoesNotStartIsStartedAgain() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    let pipeline = try #require(player.route as? EngineRoute).stage.pipeline
    player.play()
    // This comes right after the start.
    pipeline.perform { $0.clock.rate = 0 }
    try await wait(player, "plays") { player.currentTime > 0.3 }
    #expect(player.status == .playing)
  }

  @Test func pausingImmediatelyAfterARateChangeStopsTheClock() async throws {
    let server = try await MediaServer(await StreamMaker().files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    player.rate = 4
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    player.rate = 1
    player.pause()
    try await wait(player, "pauses") { player.status == .paused }
    let place = player.currentTime
    try await Task.sleep(for: .milliseconds(300))
    #expect(abs(player.currentTime - place) < 0.05, "\(place) \(player.currentTime)")
  }

  @Test func aSeekShowsExactlyThePictureOfItsPosition() async throws {
    let server = try await MediaServer(await StreamMaker().files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    let theater = try Theater(player)
    defer { theater.close() }
    for time in [7.3, 2.6, 11.0, 0.0, 5.9] {
      try await player.seek(to: time)
      #expect(abs(player.currentTime - time) < 0.001)
      #expect(player.status == .paused)
      try await expectPicture(of: time, player)
    }
    #expect(player.seekTarget == nil)
  }

  /// A finger on a timeline asks for more positions than anybody can show.
  @Test func theLastOfManySeeksCounts() async throws {
    let server = try await MediaServer(await StreamMaker().files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    for round in 0..<4 {
      for step in 0..<10 {
        Task { try? await player.seek(to: Double(round + step)) }
        try await Task.sleep(for: .milliseconds(7))
      }
      let last = 11.5 - Double(round) * 2.7
      try await player.seek(to: last)
      #expect(abs(player.currentTime - last) < 0.001)
    }
  }

  /// The decoder needs a while for these pictures, and a seek must not return before it is done.
  @Test func aSeekReturnsWithItsPicture() async throws {
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    defer { try? FileManager.default.removeItem(at: file) }
    let size = CGSize(width: 3840, height: 2160)
    try await StreamMaker(duration: 8, segment: 4, sizes: [size]).film(to: file)
    let player = Player.undisturbed()
    defer { player.close() }
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(file, options: options)
    let theater = try Theater(player)
    defer { theater.close() }
    try await expectPicture(of: 0, player)
    for time in [3.8, 7.6, 3.6] {
      let start = ContinuousClock.now
      try await player.seek(to: time)
      let landing = ContinuousClock.now - start
      try await expectPicture(of: time, player)
      // After that it only has to be drawn.
      #expect(ContinuousClock.now - start < landing * 2, "\(time) after \(landing)")
    }
  }

  /// The decoder needs long for these pictures, because it begins far before them.
  @Test func aSeekWaitsForNoPictureThatNobodySees() async throws {
    let maker = StreamMaker(
      duration: 8, segment: 8, sizes: [CGSize(width: 3840, height: 2160)], frameRate: 60)
    let film = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    defer { try? FileManager.default.removeItem(at: film) }
    try await maker.film(to: film)
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(film, autoplay: true)
    try await wait(player, "plays") { player.currentTime > 0.2 }
    var fastest = Duration.seconds(1)
    for time in [7.0, 6.5, 7.2, 6.7, 7.1] {
      let start = ContinuousClock.now
      try await player.seek(to: time)
      fastest = min(fastest, .now - start)
      // The film goes on while the test waits for its turn.
      let late = player.currentTime - time
      #expect(late > -0.05 && .seconds(late) < .now - start + .seconds(0.05), "\(late)")
    }
    #expect(fastest < .milliseconds(250), "\(fastest)")
  }

  /// The pictures of this film begin at times that nobody can write down exactly.
  @Test func aSeekToTheBeginningOfAPictureShowsThatOne() async throws {
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    defer { try? FileManager.default.removeItem(at: file) }
    try await StreamMaker(frameRate: 3).film(to: file)
    // The encoder of a simulator needs two seconds until its pictures are as gray as they should.
    for count in [31, 10, 17, 8, 25, 7, 20, 11] {
      let begin = Double(count) / 3
      // Many players only know whole milliseconds. Then the picture before is right as well.
      let cut = (begin * 1_000).rounded(.down) / 1_000
      let levels = [begin, begin - 1.0 / 3].map { StreamMaker.level(at: $0 + 0.001) }
      let player = Player.undisturbed()
      defer { player.close() }
      var options = PlaybackOptions()
      options.route = .engine
      options.start = cut
      try await player.open(file, options: options)
      let theater = try Theater(player)
      defer { theater.close() }
      try await wait(player, "shows \(cut)") { (try? level(player)).map(levels.contains) == true }
      for time in [0, begin, 0, cut] {
        let start = ContinuousClock.now
        try await player.seek(to: time)
        #expect(ContinuousClock.now - start < .milliseconds(600), "\(time)")
        if time != cut { try await expectPicture(of: time + 0.001, player) }
      }
      try await wait(player, "shows \(cut)") { (try? level(player)).map(levels.contains) == true }
    }
  }

  /// Some pictures only show while the clock moves a little. With sound, the next seek would
  /// wait for the audio hardware then, for 50 to 100 ms.
  @Test func aSeekAwayFromAPictureThatWasDrawnIsFast() async throws {
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    defer { try? FileManager.default.removeItem(at: file) }
    try await StreamMaker(duration: 8).film(to: file)
    let player = Player.undisturbed()
    defer { player.close() }
    var options = PlaybackOptions()
    options.route = .engine
    player.isMuted = true
    try await player.open(file, options: options)
    let theater = try Theater(player)
    defer { theater.close() }
    let clock = try #require(player.route as? EngineRoute).stage.pipeline.clock
    var place = 12.5
    while clock.rate == 0 {
      try await player.seek(to: place / 24)
      place += 1
    }
    // The sound waited for the picture, and is there for whoever plays now.
    player.play()
    try await wait(player, "plays") { clock.rate == 1 }
    #expect(clock.renderers.contains { $0 is AVSampleBufferAudioRenderer })
    player.pause()
    var times: [Duration] = []
    for count in stride(from: 3, to: 190, by: 7) {
      let isDrawing = clock.rate > 0
      let start = ContinuousClock.now
      try await player.seek(to: (Double(count) + 0.5) / 24)
      if isDrawing { times.append(ContinuousClock.now - start) }
      try await Task.sleep(for: .milliseconds(30))
    }
    #expect(times.count > 5)
    #expect(try #require(times.min()) < .milliseconds(40), "\(times)")
  }

  /// No picture belongs to a place before the first one or after the last one.
  @Test(arguments: [
    (StreamMaker(duration: 4, delay: 0.5), [0, 0.2, 0.45]),
    (StreamMaker(duration: 3, soundDuration: 8), [5, 7, 4]),
  ])
  func aSeekToAPlaceWithoutAPictureArrives(film: StreamMaker, places: [Double]) async throws {
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    defer { try? FileManager.default.removeItem(at: file) }
    try await film.film(to: file)
    let player = Player.undisturbed()
    defer { player.close() }
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(file, options: options)
    let theater = try Theater(player)
    defer { theater.close() }
    for place in places {
      try await player.seek(to: 2)
      let start = ContinuousClock.now
      try await player.seek(to: place)
      #expect(ContinuousClock.now - start < .milliseconds(600), "\(place)")
      #expect(abs(player.currentTime - place) < 0.001)
    }
    player.play()
    try await wait(player, "plays") { player.currentTime > places[2] + 0.2 }
  }

  /// The system marks its own pictures too, with something that nobody else can read.
  @Test func theSystemCanMakeAThumbnailInTheMeantime() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = Player.undisturbed()
    defer { player.close() }
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(clip, options: options)
    for time in [0.5, 1, 1.5] {
      try await player.seek(to: time)
      let generator = AVAssetImageGenerator(asset: AVURLAsset(url: clip))
      let place = CMTime(seconds: time, preferredTimescale: 600)
      #expect(try await generator.image(at: place).image.width > 0)
    }
  }

  /// The end that an older seek reached says nothing about the seek after it.
  @Test func aSeekAwayFromTheEndArrivesWhereItGoes() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    for round in 0..<8 {
      let earlier = Task { try? await player.seek(to: 6) }
      while player.seekTarget != 6 { await Task.yield() }
      // The application is busy while the player reaches the end, and hears of it late.
      Self.block(for: 0.15)
      let last = 1 + Double(round) * 0.5
      try await player.seek(to: last)
      #expect(abs(player.currentTime - last) < 0.001, "\(player.currentTime), not \(last)")
      #expect(player.status == .paused)
      await earlier.value
    }
  }

  private static func block(for seconds: TimeInterval) { Thread.sleep(forTimeInterval: seconds) }

  /// Nothing comes after the end, and still a seek to it arrives, also a second time.
  @Test func aSeekToTheEndArrives() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    for _ in 0..<2 {
      try await player.seek(to: 6)
      #expect(abs(player.currentTime - 6) < 0.1)
      try await wait(player, "the end") { player.status == .ended }
    }
  }

  /// 24 pictures in a second have times that no fraction of a second hits by chance.
  @Test func aStepIsExactlyOnePicture() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    let theater = try Theater(player)
    defer { theater.close() }
    #expect(try await player.step(.backward) == nil)
    player.play()
    try await wait(player, "plays into the second segment") { player.currentTime > 2.1 }
    let first = try #require(try await player.step(.forward))
    #expect(!player.isPlaying)
    for count in 1...4 {
      let time = try #require(try await player.step(.forward))
      #expect(abs(time - first - Double(count) / 24) < 0.002)
      #expect(abs(player.currentTime - time) < 0.001)
    }
    // The layer has more pictures than these in advance, and then it needs new ones.
    for _ in 1...20 {
      let time = try #require(try await player.step(.forward))
      try await expectPicture(of: time, player)
    }
    try await expectPicture(of: player.currentTime, player)
    let last = player.currentTime
    for count in 1...8 {
      let time = try #require(try await player.step(.backward))
      let expected = (last * 24).rounded() - Double(count)
      #expect(Int(time * 24 + 0.05) == Int(expected), "\(time * 24) after \(last * 24)")
    }
    try await expectPicture(of: player.currentTime, player)
    try await player.seek(to: 5.9)
    while let time = try await player.step(.forward) { #expect(time < 6) }
    #expect(abs(player.currentTime - 143.0 / 24) < 0.002)
    #expect(player.status == .paused)
  }

  @Test func mediaThatIsHereIsNotLoadedAgain() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    try await wait(player, "loads everything") {
      player.bufferedRanges.contains { $0.lowerBound < 0.1 && $0.upperBound > 5.8 }
    }
    let count = server.requests.count
    for time in [5.0, 1.0, 3.5] { try await player.seek(to: time) }
    #expect(server.requests.count == count)
  }

  @Test func aViewerChoosesAQualityOrLeavesItToTheNetwork() async throws {
    let maker = StreamMaker(sizes: [
      CGSize(width: 320, height: 180), CGSize(width: 640, height: 360),
      CGSize(width: 960, height: 540),
    ])
    let server = try await MediaServer(await maker.files())
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    #expect(player.videoTracks.count == 3)
    #expect(player.audioTracks.map(\.language) == ["en"])
    #expect(player.selectedVideoTrack == nil)
    player.play()
    try await wait(player, "climbs", seconds: 15) {
      player.currentVideoTrack == player.videoTracks[2]
    }
    player.selectedVideoTrack = player.videoTracks[0]
    #expect(player.selectedVideoTrack == player.videoTracks[0])
    try await wait(player, "takes the smallest") {
      player.currentVideoTrack == player.videoTracks[0]
    }
    // The choice shows at once, so there can be a moment without media.
    try await wait(player, "goes on") { player.status == .playing }
    player.selectedVideoTrack = nil
    #expect(player.selectedVideoTrack == nil)
  }

  @Test func aServerThatFailsForAMomentIsAskedAgain() async throws {
    let broken = Counter()
    let server = try await MediaServer(await StreamMaker(duration: 6).files()) {
      request, response in
      guard request.path.hasSuffix("1.m4s"), broken.next() <= 2 else { return response }
      return .status(503)
    }
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(server, player)
    player.rate = 2
    player.play()
    try await wait(player, "plays to the end", seconds: 20) { player.status == .ended }
  }

  @Test(arguments: [false, true]) func aDeliveryNetworkHearsHowItGoes(
    usesHeaders: Bool
  ) async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    var options = PlaybackOptions()
    options.route = .engine
    options.clientData = ClientData(contentID: "a film, \"one\"", usesHeaders: usesHeaders)
    try await player.open(server.url.appending(path: "index.m3u8"), options: options)
    player.rate = 4
    player.play()
    try await wait(player, "plays to the end") { player.status == .ended }
    let told = server.requests.map { request in
      #expect(request.path.contains("?CMCD=") == !usesHeaders, "\(request.path)")
      return usesHeaders
        ? request.headers["cmcd-session"] ?? "" : request.path.removingPercentEncoding ?? ""
    }
    for told in told { #expect(told.contains(##"cid="a film, \"one\"""##), "\(told)") }
    // One name for the whole session.
    let sessions = Set(told.map { $0.firstMatch(of: /sid="([^"]+)"/).map { String($0.1) } })
    #expect(sessions.count == 1 && sessions.first??.count == 36, "\(sessions)")
    if usesHeaders {
      let objects = server.requests.compactMap { $0.headers["cmcd-object"] }
      #expect(objects.contains { $0.contains("ot=v,") }, "\(objects)")
    }
  }

  @Test func theNextRouteGoesOnAtTheSamePlace() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 12).files())
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    var options = PlaybackOptions()
    options.subtitleLanguages = []
    try await player.open(server.url.appending(path: "index.m3u8"), options: options)
    #expect(player.activeRoute == .engine)
    try await player.seek(to: 6)
    player.play()
    try await wait(player, "plays") { player.currentTime > 6.3 }
    player.receive(.declined(PlaybackError(.unsupported, "a codec that this device lacks")))
    #expect(player.activeRoute == .system && player.isPlaying)
    try await wait(player, "goes on") { player.status == .playing && player.currentTime > 6.5 }
    #expect(player.currentTime < 8)
  }

  @Test func whatCannotBeOpenedSaysWhy() async throws {
    let server = try await MediaServer { _ in .status(404) }
    let player = Player.undisturbed()
    await #expect(throws: PlaybackError.self) { try await open(server, player) }
    guard case .failed(let error) = player.status else {
      Issue.record("\(player.status)")
      return
    }
    #expect(error.reason == .refused(status: 404))
    #expect(!player.isPlaying)
    player.close()
    #expect(player.status == .idle)
  }
}

/// Counts from one.
final class Counter: Sendable {
  private let count = Mutex(0)
  func next() -> Int {
    count.withLock {
      $0 += 1
      return $0
    }
  }
}
