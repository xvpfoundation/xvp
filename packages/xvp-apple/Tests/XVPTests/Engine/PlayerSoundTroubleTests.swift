import AVFoundation
import Testing

@testable import XVP

/// What a viewer does while the reader takes over, and what can go wrong with it.
extension PlayerSoundTests {
  @Test func whatChangesDuringTheHandoverCounts() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.rate = 2
    player.subtitleDelay = 1
    player.volume = 0.3
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    player.equalizer = .bass
    player.rate = 1
    player.subtitleDelay = 0
    player.volume = 1
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.classic?.preferredRate == 1 && player.classic?.subtitleDelay == 0)
    #expect(player.classic?.volume == 1 && player.classic?.isMuted == true)
    let (place, start) = (player.currentTime, ContinuousClock.now)
    try await wait(player, "goes on") { player.currentTime > place + 1 }
    #expect(ContinuousClock.now - start > .milliseconds(850))
  }

  /// The last moment for a choice is not known, so this tries many.
  @Test func aTrackChosenDuringTheHandoverCounts() async throws {
    let url = try await film("eng", "eng", "fra")
    for moment in 0..<14 {
      let player = try await opened(url) { $0.start = 5 }
      defer { player.close() }
      player.equalizer = .bass
      try await Task.sleep(for: .milliseconds(moment * 5))
      player.selectedAudioTrack = player.audioTracks.last
      try await wait(player, "changes") { player.activeRoute == .reader }
      try await wait(player, "plays the choice") {
        player.classic?.media?.tracks.last { $0.kind == .audio }?.selected == true
      }
      #expect(player.selectedAudioTrack?.language == "fr", "after \(moment * 5) ms")
    }
  }

  /// Somebody who looks for a place is somewhere else each time that the reader arrives.
  @Test func lookingForAPlaceDoesNotEndTheHandover() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.equalizer = .bass
    for index in 0..<40 {
      try await player.seek(to: (index.isMultiple(of: 2) ? 0 : 10) + Double(index) / 100)
      try await Task.sleep(for: .milliseconds(25))
    }
    #expect(player.canChangeSound)
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(abs(player.currentTime - 10.39) < 0.01, "\(player.currentTime)")
  }

  /// The reader begins to play before anybody hears it, so nothing stops in between.
  @Test func nothingWaitsForTheReader() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    let watch = Watch(player)
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    let (place, start) = (player.currentTime, ContinuousClock.now)
    try await Task.sleep(for: .milliseconds(300))
    let elapsed = (ContinuousClock.now - start) / .seconds(1)
    #expect(abs(player.currentTime - place - elapsed) < 0.03, "\(player.currentTime - place)")
    #expect(watch.end() && watch.statuses == [.playing], "\(watch.statuses)")
  }

  /// Lose the source of the reader for good.
  private func breakReader(_ player: Player) throws {
    let classic = try #require(player.classic)
    classic.sampleFailed(
      403, output: try #require(classic.software), connection: try #require(classic.connection))
    #expect(classic.state == .failed)
  }

  @Test func theRouteBeforeHasTheSameSoundAndPlace() async throws {
    let player = try await opened(try await film("eng", "eng", "fra"))
    defer { player.close() }
    player.selectedAudioTrack = player.audioTracks[1]
    player.equalizer = .bass
    try await player.seek(to: 6)
    player.play()
    try await wait(player, "changes") {
      player.activeRoute == .reader && player.currentTime > 6.2
    }
    let watch = Watch(player)
    let place = player.currentTime
    try breakReader(player)
    #expect(abs(player.currentTime - place) < 0.2, "\(player.currentTime)")
    #expect(player.audioTracks.count == 3)
    try await wait(player, "goes on") {
      player.activeRoute == .engine && player.status == .playing
        && player.currentTime > place + 0.3
    }
    #expect(player.currentTime < place + 2)
    #expect(player.selectedAudioTrack == player.audioTracks[1])
    #expect(watch.end(), "\(watch.statuses)")
  }

  @Test func theRouteBeforeHasTheSameSubtitles() async throws {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let player = try await opened(url)
    defer { player.close() }
    player.selectedAudioTrack = player.audioTracks[1]
    let subtitles = try #require(player.subtitleTracks.first)
    player.selectedSubtitleTrack = subtitles
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    try breakReader(player)
    try await wait(player, "goes back") {
      player.activeRoute == .engine && player.status == .paused
    }
    #expect(player.selectedAudioTrack?.language == "fr")
    #expect(player.selectedSubtitleTrack == player.subtitleTracks.first)
  }

  /// Both draw subtitles that are pictures.
  @Test func theRouteBeforeHasTheSamePicturesOfSubtitles() async throws {
    let film = try #require(Bundle.module.url(forResource: "sup", withExtension: "mkv"))
    let player = try await opened(film)
    defer { player.close() }
    let subtitles = try #require(player.subtitleTracks.first)
    player.selectedSubtitleTrack = subtitles
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.selectedSubtitleTrack?.codec == subtitles.codec)
    try breakReader(player)
    try await wait(player, "goes back") {
      player.activeRoute == .engine && player.status == .paused
    }
    #expect(player.selectedSubtitleTrack == subtitles)
  }

  /// A seek that finds the source gone arrives with the route that goes on.
  @Test func aSeekThatTheReaderCannotFinishArrives() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    let seek = Task { try await player.seek(to: 8) }
    for _ in 0..<100 where player.classic?.requestedPosition == nil { await Task.yield() }
    try breakReader(player)
    try await seek.value
    #expect(player.activeRoute == .engine)
    #expect(player.status == .paused)
    #expect(abs(player.currentTime - 8) < 0.05, "\(player.currentTime)")
  }

  /// Like the engine, the reader goes there as soon as it can.
  @Test(arguments: [nil, XVPEqualizer.bass])
  func aSeekWhileTheSourceOpensArrives(_ equalizer: XVPEqualizer?) async throws {
    let data = try Data(contentsOf: try await film("eng"))
    let server = try await MediaServer { request in
      var response = MediaServer.Response.file(data, for: request)
      response.delay = .milliseconds(50)
      return response
    }
    for moment in [0, 60, 120, 180, 240] {
      let player = Player.undisturbed()
      defer { player.close() }
      player.isMuted = true
      player.equalizer = equalizer
      var options = PlaybackOptions()
      options.start = 3
      let opening = Task {
        try await player.open(server.url.appending(path: "film.mov"), options: options)
      }
      for _ in 0..<100 where player.status == .idle { await Task.yield() }
      try await Task.sleep(for: .milliseconds(moment))
      let first = Task { try await player.seek(to: 5) }
      for _ in 0..<100 where player.seekTarget == nil { await Task.yield() }
      try await player.seek(to: 9)
      #expect(abs(player.currentTime - 9) < 0.05, "\(player.currentTime) after \(moment) ms")
      try await first.value
      try await opening.value
      #expect(player.seekTarget == nil && player.status == .paused)
      #expect(player.activeRoute == (equalizer == nil ? .engine : .reader))
    }
  }

  @Test func aSeekWhileTheReaderDeclinesArrives() async throws {
    let server = try await hidden()
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    player.equalizer = .bass
    let opening = Task { try await player.open(server.url.appending(path: "film")) }
    try await wait(player, "begins") { player.status != .idle }
    try await player.seek(to: 5)
    #expect(player.activeRoute == .engine && !player.canChangeSound)
    #expect(abs(player.currentTime - 5) < 0.05, "\(player.currentTime)")
    try await opening.value
  }

  /// A copy of `Tracks.mkv` that says that its second sound describes the picture.
  private func described() throws -> URL {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    var data = try Data(contentsOf: url)
    // Each track has a number of eight bytes. Four are enough, and leave room for the flag.
    let mark = Data([0x73, 0xC5, 0x88])
    var place = data.startIndex
    for _ in ["picture", "first sound", "second sound"] {
      place = try #require(data[place...].range(of: mark)).upperBound
    }
    let number = data[place..<place + 4]
    data.replaceSubrange(
      place - 3..<place + 8, with: [0x73, 0xC5, 0x84] + number + [0x55, 0xAC, 0x81, 0x01])
    let copy = FileManager.default.temporaryDirectory.appending(path: "\(UUID()).mkv")
    try data.write(to: copy)
    return copy
  }

  @Test func theReaderFindsTheSoundThatDescribesThePicture() async throws {
    let url = try described()
    defer { try? FileManager.default.removeItem(at: url) }
    let player = Player.undisturbed()
    defer { player.close() }
    for (language, wish, expected) in [
      (nil, true, 1), ("fr", true, 1), ("en", true, 0), (nil, nil, 0), (nil, false, 0),
      ("fr", false, 1),
    ] as [(String?, Bool?, Int)] {
      var options = PlaybackOptions()
      options.audioLanguage = language
      options.prefersAudioDescription = wish
      for equalizer in [nil, XVPEqualizer.bass] {
        player.equalizer = equalizer
        try await player.open(url, options: options)
        #expect(player.activeRoute == (equalizer == nil ? .engine : .reader))
        #expect(player.audioTracks.map(\.describesVideo) == [false, true])
        #expect(
          player.selectedAudioTrack == player.audioTracks[expected],
          "\(language ?? "-") \(wish.map(\.description) ?? "-") \(player.activeRoute as Any)")
      }
    }
  }

  /// The reader only knows the languages of DASH, so the sound stays as it is.
  @Test func aDescriptionInDASHIsWorthMoreThanAnEqualizer() async throws {
    let server = try await dash([("en", false), ("en", true)])
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    player.equalizer = .bass
    var options = PlaybackOptions()
    options.prefersAudioDescription = true
    try await player.open(server.url.appending(path: "film.mpd"), options: options, autoplay: true)
    try await wait(player, "knows the sound") { player.selectedAudioTrack != nil }
    #expect(player.selectedAudioTrack?.describesVideo == true)
    try await wait(player, "tries") { !player.canChangeSound }
    try await wait(player, "goes on") { player.currentTime > 1 }
    #expect(player.activeRoute == .engine)
    #expect(player.selectedAudioTrack?.describesVideo == true)
  }

  /// The reader cannot get closer than that, since the player is always on its way back.
  @Test func aVeryShortSectionGoesOn() async throws {
    let player = try await opened(try await film("eng")) { $0.start = 3 }
    defer { player.close() }
    player.repeatedSection = 3...3.15
    player.play()
    try await Task.sleep(for: .milliseconds(300))
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    for _ in 0..<50 {
      #expect((2.99...3.5).contains(player.currentTime), "\(player.currentTime)")
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(player.isPlaying && player.repeatedSection == 3...3.15)
  }

  /// The outputs fill again for each delay, and the film stands still for that.
  @Test func theFilmGoesOnUnderASlider() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.play()
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    let (place, start) = (player.currentTime, ContinuousClock.now)
    var missed = 0
    for step in 1...80 {
      player.audioDelay = Double(step) / 400
      player.equalizer = XVPEqualizer(gains: Array(repeating: Int8(step % 11 + 1), count: 10))
      if try options(player).equalizer != player.equalizer { missed += 1 }
      try await Task.sleep(for: .milliseconds(15))
    }
    // A seek is on its way for some of them.
    #expect(missed < 40, "\(missed)")
    let elapsed = (ContinuousClock.now - start) / .seconds(1)
    #expect(player.currentTime - place > elapsed * 0.6, "\(player.currentTime - place)")
    try await wait(player, "arrives", seconds: 1) {
      player.classic?.options.audioDelay == player.audioDelay
    }
  }

  /// An application can still use the tools of the older player.
  @Test func changesOfTheOlderPlayerStay() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    var options = PlaybackOptions()
    options.route = .reader
    try await player.open(try await film("eng"), options: options)
    let classic = try #require(player.classic)
    #expect(classic.setEqualizer(.dialogue))
    try await classic.setAudioDelay(0.1)
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    try await player.seek(to: 4)
    player.pause()
    try await Task.sleep(for: .milliseconds(200))
    #expect(classic.options.equalizer == .dialogue && classic.options.audioDelay == 0.1)
    // The value of the player counts from the moment that it changes.
    player.equalizer = .bass
    player.audioDelay = -0.1
    try await wait(player, "changes") {
      classic.options.equalizer == .bass && classic.options.audioDelay == -0.1
    }
    player.equalizer = nil
    // The new delay still moves the reader, and it takes no other change until it is there.
    try await wait(player, "goes back") { classic.options.equalizer == nil }
  }

  /// If the options need the reader, nothing else is left to try.
  @Test func aSourceIsNotOpenedAgainForItsOptions() async throws {
    func requests(_ change: (Player, inout PlaybackOptions) -> Void) async throws -> Int {
      let server = try await MediaServer { _ in .status(404) }
      let player = Player.undisturbed()
      var options = PlaybackOptions()
      change(player, &options)
      let error = await #expect(throws: PlaybackError.self) {
        try await player.open(server.url.appending(path: "film.mp4"), options: options)
      }
      #expect(error?.reason == .refused(status: 404))
      return server.requests.count
    }
    let once = try await requests { $1.route = .reader }
    #expect(try await requests { $1.processing.equalizer = .bass } == once)
    #expect(try await requests { $1.processing.audioDelay = 0.1 } == once)
    #expect(
      try await requests {
        $1.route = .reader
        $0.equalizer = .bass
      } == once)
  }

  /// Whether this process has a file open. New files get the lowest number that is free.
  private func isOpen(_ url: URL) -> Bool {
    let path = url.resolvingSymlinksInPath().path(percentEncoded: false)
    return (0..<Int32(2048)).contains { descriptor in
      var name = [CChar](repeating: 0, count: Int(MAXPATHLEN))
      guard fcntl(descriptor, F_GETPATH, &name) != -1 else { return false }
      return name.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }.hasSuffix(path)
    }
  }

  @Test func nothingReadsTheFileAfterAShutdown() async throws {
    let url = try await film("eng", "eng", "fra")
    var options = PlaybackOptions()
    options.route = .reader
    let player = Player.undisturbed()
    for round in 0..<60 {
      try await player.open(url, options: options)
      try await Task.sleep(for: .microseconds(round * 200))
      await player.shutdown()
      #expect(!isOpen(url), "round \(round)")
    }
    // The same for the search alone.
    for round in 0..<40 {
      let search = Task { await XVPMedia.cover(of: url) }
      try await Task.sleep(for: .microseconds(round * 100))
      search.cancel()
      _ = await search.value
      #expect(!isOpen(url), "round \(round)")
    }
  }
}
