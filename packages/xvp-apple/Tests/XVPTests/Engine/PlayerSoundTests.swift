import AVFoundation
import Synchronization
import Testing

@testable import XVP

/// Changes of the sound, for which the reader goes on for another route.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct PlayerSoundTests {
  struct Stalled: Error, CustomStringConvertible { let description: String }

  /// What happened to a player since a test began to watch it.
  @MainActor final class Watch {
    private(set) var statuses: [PlaybackStatus] = []
    private(set) var stopped = false
    private var work: Task<Void, Never>?

    init(_ player: Player) {
      let isPlaying = player.isPlaying
      work = Task { [weak self, weak player] in
        while !Task.isCancelled, let status = player?.status {
          if self?.statuses.last != status { self?.statuses.append(status) }
          if player?.isPlaying != isPlaying { self?.stopped = true }
          await Task.yield()
        }
      }
    }

    /// Whether the player neither ended nor failed, and never changed its mind.
    func end() -> Bool {
      work?.cancel()
      return !stopped
        && statuses.allSatisfy {
          switch $0 {
          case .failed, .ended, .idle: false
          default: true
          }
        }
    }
  }

  func wait(
    _ player: Player, _ reason: String, seconds: Double = 10, until isTrue: () -> Bool
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while !isTrue() {
      if case .failed(let error) = player.status { throw error }
      guard ContinuousClock.now < deadline else {
        throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime)")
      }
      try await Task.sleep(for: .milliseconds(5))
    }
  }

  private static var films: [String: Task<Void, any Error>] = [:]

  /// Plain sound exercises reader handover. AAC can stay on the engine.
  func film(_ sounds: String..., aac: Bool = false) async throws -> URL {
    let name = sounds.joined(separator: "-") + (aac ? ".mp4" : ".mov")
    // Another run of the tests can make the same films at the same time.
    let process = ProcessInfo.processInfo.processIdentifier
    let folder = URL.temporaryDirectory.appending(path: "xvp-sound-tests-\(process)")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let url = folder.appending(path: name)
    let made =
      Self.films[name]
      ?? Task {
        try? FileManager.default.removeItem(at: url)
        try await StreamMaker(packsSound: aac).film(sounds: sounds, to: url)
      }
    Self.films[name] = made
    try await made.value
    return url
  }

  func opened(
    _ url: URL, _ change: (inout PlaybackOptions) -> Void = { _ in }
  ) async throws -> Player {
    let player = Player.undisturbed()
    player.isMuted = true
    var options = PlaybackOptions()
    options.subtitleLanguages = []
    change(&options)
    try await player.open(url, options: options)
    #expect(player.activeRoute == (options.route == .reader ? .reader : .engine))
    #expect(player.canChangeSound)
    return player
  }

  /// The sound that the decoders of the reader make.
  func options(_ player: Player) throws -> ProcessingOptions {
    try #require(player.classic).options
  }

  @Test func aFilmThatPlaysGoesOnWithTheReader() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.rate = 1.25
    player.volume = 0.5
    player.play()
    try await wait(player, "plays") { player.currentTime > 2 }
    let watch = Watch(player)
    let start = ContinuousClock.now
    let position = player.currentTime
    player.equalizer = .bass
    #expect(player.activeRoute == .engine, "It plays until the reader is ready.")
    try await wait(player, "changes") { player.activeRoute == .reader }
    let elapsed = (ContinuousClock.now - start) / .seconds(1) * 1.25
    #expect(abs(player.currentTime - position - elapsed) < 0.3, "\(player.currentTime)")
    let place = player.currentTime
    try await wait(player, "goes on") { player.currentTime > place + 0.5 }
    #expect(watch.end(), "\(watch.statuses)")
    #expect(!watch.statuses.contains(.loading), "\(watch.statuses)")
    #expect(try options(player).equalizer == .bass)
    #expect(player.classic?.preferredRate == 1.25 && player.classic?.volume == 0.5)
    #expect(player.canChangeSound && player.routeFailure == nil)
    // It stays there, and the worker with it.
    let worker = player.classic?.software?.worker
    player.equalizer = .dialogue
    #expect(try options(player).equalizer == .dialogue)
    player.equalizer = nil
    #expect(try options(player).equalizer == nil)
    #expect(player.activeRoute == .reader && player.classic?.software?.worker == worker)
    try await wait(player, "ends") { player.status == .ended }
  }

  #if DEBUG
    @Test func localSoundCanMoveFiveSecondsEitherWay() async throws {
      let url = try await film("eng", "fra", aac: true)
      let player = try await opened(url) {
        $0.processing.allowsExtendedAudioDelay = true
      }
      defer { player.close() }
      try await player.seek(to: 6)
      player.audioDelay = 5
      try await wait(player, "delayed sound") { player.activeRoute == .reader }
      #expect(player.audioTracks.map(\.language) == ["en", "fr"])
      let reader = try #require(player.classic)
      for delay in [5.0, -5, -0.2, 0.01, 0] {
        player.audioDelay = delay
        try await wait(player, "adjusts") {
          reader.options.audioDelay == delay && reader.progress.audioPresentationTime != nil
        }
        try await player.seek(to: 6)
        try await wait(player, "seeks") { reader.progress.audioPresentationTime != nil }
        let raw = try #require(reader.progress.audioTimestamp)
        let presentation = try #require(reader.progress.audioPresentationTime)
        #expect(abs(presentation - raw - delay) < 0.0001)
        #expect(abs(presentation - player.currentTime) < 0.5)
        #expect(abs(player.currentTime - 6) < 0.001)
      }
      player.audioDelay = -7
      #expect(player.audioDelay == -5)
      try await player.open(url)
      #expect(player.audioDelay == 0)
      #expect(player.activeRoute == .engine)
    }

    @Test(arguments: ["mp4", "mpg"])
    func localTracksArriveInTimeOrderAtZeroDelay(_ format: String) async throws {
      // The writer puts sound first. The program stream has runs of pictures first.
      let player: Player
      if format == "mp4" {
        player = try await opened(try await film("eng", aac: true)) { $0.route = .reader }
      } else {
        let url = try #require(Bundle.module.url(forResource: "Disc", withExtension: format))
        player = try await opened(url) { $0.route = .reader }
      }
      defer { player.close() }
      player.equalizer = .bass
      try await wait(player, "changes") { player.activeRoute == .reader }
      player.equalizer = nil
      let reader = try #require(player.classic)
      let previous = SoftwareOutput.observeSubmission
      defer { SoftwareOutput.observeSubmission = previous }
      var latest = 0.0
      var reversal = 0.0
      var audio = 0
      var video = 0
      SoftwareOutput.observeSubmission = { output, sample in
        previous?(output, sample)
        guard output === reader.software else { return }
        let time = sample.presentationTimeStamp.seconds
        reversal = max(reversal, latest - time)
        latest = max(latest, time)
        if sample.imageBuffer == nil { audio += 1 } else { video += 1 }
      }
      try await player.seek(to: 2)
      player.play()
      try await wait(player, "plays") { player.currentTime > 3.5 }
      #expect(audio > 30 && video > 20)
      #expect(reversal < 0.001)
    }

    @Test func earlySoundKeepsUpAfterTurningOffTheEqualizer() async throws {
      let player = try await opened(try await film("eng")) {
        $0.processing.allowsExtendedAudioDelay = true
      }
      defer { player.close() }
      player.equalizer = .bass
      try await wait(player, "changes") { player.activeRoute == .reader }
      player.equalizer = nil
      let reader = try #require(player.classic)
      let previous = SoftwareOutput.observeSubmission
      defer { SoftwareOutput.observeSubmission = previous }
      var submitted = 0
      var late = 0
      SoftwareOutput.observeSubmission = { output, sample in
        previous?(output, sample)
        guard output === reader.software, sample.imageBuffer == nil,
          output.clockRate > 0, output.position > 0.2
        else { return }
        submitted += 1
        if sample.presentationTimeStamp.seconds + sample.duration.seconds <= output.position {
          late += 1
        }
      }
      player.audioDelay = -5
      try await wait(player, "advances") { reader.options.audioDelay == -5 }
      player.play()
      try await wait(player, "plays") { player.currentTime > 1 }
      #expect(submitted > 0)
      #expect(late == 0)
    }

    @Test func equalizerKeepsRoundedSoundContinuous() async throws {
      // Matroska stores these times in milliseconds. One AAC block lasts 1024 / 44100 s.
      let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
      let player = try await opened(url)
      defer { player.close() }
      player.play()
      try await wait(player, "plays") { player.currentTime > 0.2 }
      player.equalizer = .bass
      try await wait(player, "changes") { player.activeRoute == .reader }
      var end: CMTime?
      var count = 0
      var breaks = 0
      let previous = SoftwareOutput.observeSubmission
      defer { SoftwareOutput.observeSubmission = previous }
      SoftwareOutput.observeSubmission = { output, sample in
        previous?(output, sample)
        guard output === player.classic?.software, sample.imageBuffer == nil else { return }
        let start = sample.presentationTimeStamp
        if let end, start != end { breaks += 1 }
        end = start + sample.duration
        count += 1
      }
      try await wait(player, "bass") { count >= 12 }
      player.equalizer = .dialogue
      try await wait(player, "voices") { count >= 24 }
      player.equalizer = nil
      try await wait(player, "off") { count >= 48 }
      #expect(breaks == 0)
    }
  #endif

  @Test func aPausedFilmStaysWhereItIs() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    try await player.seek(to: 7.3)
    let watch = Watch(player)
    player.audioDelay = 0.1
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(abs(player.currentTime - 7.3) < 0.001, "\(player.currentTime)")
    #expect(try options(player).audioDelay == 0.1)
    let theater = try Theater(player)
    defer { theater.close() }
    guard case .samples(let layer) = player.surface else { throw Stalled(description: "No layer") }
    let expected = StreamMaker.level(at: 7.3)
    try await wait(player, "shows the picture") {
      (try? PlayerEngineTests.gray(layer)).map { abs(Int($0) - Int(expected)) <= 1 } == true
    }
    #expect(watch.end() && player.status == .paused)
  }

  @Test func nothingHappensForAFlatEqualizer() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.equalizer = .flat
    #expect(player.equalizer == nil)
    player.audioDelay = .nan
    #expect(player.audioDelay == 0)
    player.audioDelay = 7
    #expect(player.audioDelay == 0.2)
    // It was wanted for a moment only.
    player.equalizer = .bass
    player.equalizer = nil
    try await Task.sleep(for: .milliseconds(500))
    #expect(player.activeRoute == .engine && player.canChangeSound)
  }

  /// Where the first sound begins that an output gets, relative to the source.
  private func firstSound(_ player: Player, after change: () async throws -> Void) async throws
    -> Double
  {
    let starts = Mutex<[Double]>([])
    let clock = try #require(player.route as? EngineRoute).stage.pipeline.clock
    let observer = UUID()
    Outputs.soundObservers.withLock {
      $0[observer] = { sample, other in
        guard other === clock else { return }
        starts.withLock { $0.append(sample.presentationTimeStamp.seconds) }
      }
    }
    defer { Outputs.soundObservers.withLock { $0[observer] = nil } }
    // The output of a player that stands still has enough at some time.
    var count = -1
    while count != starts.withLock({ $0.count }) {
      count = starts.withLock { $0.count }
      try await Task.sleep(for: .milliseconds(300))
    }
    starts.withLock { $0 = [] }
    try await change()
    try await wait(player, "gets sound") { starts.withLock { !$0.isEmpty } }
    return starts.withLock { $0[0] }
  }

  @Test(arguments: [false, true]) func theEngineChangesAACWithoutReplacingTheClock(ofHLS: Bool)
    async throws
  {
    let server = try await MediaServer(await StreamMaker(duration: 12).files())
    let stream = server.url.appending(path: "index.m3u8")
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(ofHLS ? stream : try await film("eng", aac: true))
    let route = try #require(player.route as? EngineRoute)
    #expect(player.canChangeSound, "\(player.audioTracks)")
    let clock = route.stage.pipeline.clock
    let formats = Mutex<[(FourCharCode, Double, Double)]>([])
    let id = UUID()
    Outputs.soundObservers.withLock {
      $0[id] = { sample, other in
        guard other === clock, let type = sample.formatDescription?.mediaSubType.rawValue else {
          return
        }
        formats.withLock {
          $0.append((type, sample.presentationTimeStamp.seconds, sample.duration.seconds))
        }
      }
    }
    defer { Outputs.soundObservers.withLock { $0[id] = nil } }
    player.play()
    try await wait(player, "starts") { player.currentTime > 0.3 }
    let watch = Watch(player)
    player.equalizer = .dialogue
    try await wait(player, "hears the equalizer", seconds: 4) {
      formats.withLock { $0.last?.0 == kAudioFormatLinearPCM }
    }
    for _ in 0..<12 {
      player.equalizer = .bass
      try await Task.sleep(for: .milliseconds(50))
      player.equalizer = .dialogue
    }
    player.equalizer = nil
    try await wait(player, "goes back to AAC", seconds: 4) {
      formats.withLock { $0.last?.0 == kAudioFormatMPEG4AAC }
    }
    let samples = formats.withLock { $0 }
    for (before, after) in zip(samples, samples.dropFirst()) {
      #expect(abs(before.1 + before.2 - after.1) < 0.0001)
    }
    #expect(watch.end() && !watch.statuses.contains(.buffering))
    #expect(player.route as? EngineRoute === route)
  }

  @Test(arguments: [false, true]) func theEngineDelaysTheSoundByItself(ofHLS: Bool) async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6).files())
    let stream = server.url.appending(path: "index.m3u8")
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(ofHLS ? stream : try await film("eng", aac: true))
    for rate in [1.0, 2] {
      player.rate = rate
      player.audioDelay = 0
      let first = try await firstSound(player) { try await player.seek(to: 3) }
      for delay in [0.15, -0.1] {
        let start = try await firstSound(player) { player.audioDelay = delay }
        #expect(abs(start - first - delay * rate) < 0.001, "\(start) \(first) \(delay)")
      }
    }
    // It works while it plays, and to the end.
    player.audioDelay = 0.2
    player.play()
    let watch = Watch(player)
    let place = player.currentTime
    player.audioDelay = -0.2
    try await wait(player, "goes on") { player.currentTime > place + 0.5 }
    #expect(watch.end() && !watch.statuses.contains(.buffering), "\(watch.statuses)")
    #expect(player.activeRoute == .engine && player.canDelayAudio)
    player.audioDelay = 0.2
    let length = try #require(player.duration)
    try await player.seek(to: length - 0.5)
    var latest = 0.0
    try await wait(player, "ends") {
      latest = max(latest, player.currentTime)
      return player.status == .ended
    }
    #expect(latest <= length)
  }

  @Test func theDelayGoesOnWithEachSourceAndRoute() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    player.audioDelay = 0.15
    let film = try await film("eng")
    try await player.open(film)
    #expect(player.activeRoute == .engine)
    let late = try await firstSound(player) { try await player.seek(to: 3) }
    let first = try await firstSound(player) { player.audioDelay = 0 }
    #expect(abs(late - first - 0.15) < 0.001, "\(late) \(first)")
    player.audioDelay = 0.15
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(try options(player).audioDelay == 0.15)
  }

  @Test func theSameTracksGoOn() async throws {
    let player = try await opened(try await film("eng", "eng", "fra"))
    defer { player.close() }
    #expect(player.audioTracks.map(\.language) == ["en", "en", "fr"])
    player.selectedAudioTrack = player.audioTracks[1]
    let text = Data("1\n00:00:01,000 --> 00:00:11,000\nHello\n\n".utf8)
    let subtitles = try await player.addSubtitles(text, label: "Mine", language: "en")
    player.selectedSubtitleTrack = subtitles
    player.subtitleDelay = 0.5
    player.nowPlaying = NowPlaying(title: "Film")
    player.repeatedSection = 3...4
    try await player.seek(to: 3)
    player.play()
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.selectedAudioTrack == player.audioTracks[1])
    #expect(
      player.classic?.media?.tracks.filter { $0.kind == .audio }.map(\.selected)
        == [false, true, false])
    #expect(player.selectedSubtitleTrack == subtitles && player.subtitleDelay == 0.5)
    #expect(player.cues.map(\.text) == ["Hello"])
    #expect(player.nowPlaying?.title == "Film" && player.systemControls.isOwner)
    for _ in 0..<2 {
      try await wait(player, "nears the end") { player.currentTime > 3.7 }
      try await wait(player, "comes back") { player.currentTime < 3.3 }
    }
    #expect(player.repeatedSection == 3...4 && player.isPlaying)
  }

  @Test func subtitlesOfTheFileGoOn() async throws {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let player = try await opened(url) { $0.audioLanguage = "fr" }
    defer { player.close() }
    #expect(player.selectedAudioTrack?.language == "fr")
    player.selectedSubtitleTrack = player.subtitleTracks.first
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.selectedAudioTrack?.language == "fr")
    #expect(player.selectedSubtitleTrack == player.subtitleTracks.first)
    #expect(player.classic?.media?.tracks.first { $0.kind == .subtitle }?.selected == true)
    // Opened again, the reader comes first, with the language that the options want.
    var options = PlaybackOptions()
    options.audioLanguage = "fr"
    try await player.open(url, options: options)
    #expect(player.activeRoute == .reader && player.selectedAudioTrack?.language == "fr")
  }

  /// A finger on a slider sends more values than the outputs can follow.
  @Test func theLastOfManyChangesCounts() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.play()
    for round in 0..<3 {
      for step in 1...20 {
        player.audioDelay = Double(step) / 100
        player.equalizer = XVPEqualizer(gains: Array(repeating: Int8(step % 12), count: 10))
        try await Task.sleep(for: .milliseconds(5))
      }
      let last = 0.05 * Double(round) - 0.04
      player.audioDelay = last
      player.equalizer = .dialogue
      try await wait(player, "changes") {
        player.activeRoute == .reader && player.classic?.options.audioDelay == last
          && player.classic?.options.equalizer == .dialogue
      }
      let place = player.currentTime
      try await wait(player, "goes on") { player.currentTime > place + 0.2 }
      #expect(try options(player).audioDelay == last && player.isPlaying)
    }
  }

  /// The reader takes no change during a seek, and must not forget it.
  @Test func aChangeDuringASeekArrives() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    for (index, time) in [9.0, 2, 6].enumerated() {
      let seek = Task { try await player.seek(to: time) }
      let deadline = ContinuousClock.now + .seconds(10)
      while player.seekTarget == nil, ContinuousClock.now < deadline { await Task.yield() }
      #expect(player.seekTarget == time, "\(player.status)")
      player.audioDelay = 0.05 * Double(index + 1)
      player.equalizer = index == 1 ? nil : .dialogue
      try await seek.value
      try await wait(player, "arrives") {
        player.classic?.options.audioDelay == player.audioDelay
          && player.classic?.options.equalizer == player.equalizer
      }
      #expect(abs(player.currentTime - time) < 0.05, "\(player.currentTime)")
    }
  }

  @Test(arguments: [false, true])
  func aSeekDuringTheHandoverArrives(isSeen: Bool) async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    let theater = isSeen ? try Theater(player) : nil
    defer { theater?.close() }
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    player.equalizer = .bass
    for time in [8.0, 3, 10, 5] {
      try await player.seek(to: time)
      #expect(abs(player.currentTime - time) < 0.3, "\(player.currentTime)")
    }
    player.pause()
    try await player.seek(to: 4)
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(abs(player.currentTime - 4) < 0.01 && player.status == .paused)
  }

  @Test func whatIsNeverPossibleIsKnownAtOnce() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 6, hasSound: false).files())
    let address = server.url.appending(path: "index.m3u8")
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    #expect(player.canChangeSound)
    player.equalizer = .bass
    try await player.open(address, autoplay: true)
    #expect(player.activeRoute == .engine && !player.canChangeSound)
    #expect(player.equalizer == .bass)
    #expect(player.canDelayAudio)
    player.audioDelay = 0.1
    try await wait(player, "plays") { player.currentTime > 0.5 }
    let clip = try await film("eng")
    var options = PlaybackOptions()
    options.route = .system
    try await player.open(clip, options: options)
    #expect(player.activeRoute == .system && !player.canChangeSound && !player.canDelayAudio)
    try await player.open(MediaSource(AVURLAsset(url: clip)))
    #expect(player.activeRoute == .system && !player.canChangeSound)
    // The next one can.
    try await player.open(clip)
    #expect(player.activeRoute == .reader && player.canChangeSound)
    #expect(try self.options(player).equalizer == .bass)
    #expect(try self.options(player).audioDelay == 0.1)
    player.close()
    #expect(player.canChangeSound)
  }

  /// An address that does not say that it is HLS.
  func hidden() async throws -> MediaServer {
    let files = try await StreamMaker(duration: 8).files()
    return try await MediaServer { request in
      let path = String(request.path.dropFirst())
      guard let data = files[path == "film" ? "index.m3u8" : path] else { return .status(404) }
      let isList = path == "film" || path.hasSuffix("m3u8")
      return .file(
        data, for: request, type: isList ? "application/vnd.apple.mpegurl" : "video/mp4")
    }
  }

  /// A film as DASH. Each sound has a language, and can describe the picture.
  func dash(
    _ sounds: [(language: String, describes: Bool)], events: String = ""
  ) async throws -> MediaServer {
    var files = try await StreamMaker(duration: 8).files()
    let sets = sounds.enumerated().map { index, sound in
      let role = #"<Role schemeIdUri="urn:mpeg:dash:role:2011" value="description"/>"#
      return """
        <AdaptationSet mimeType="audio/mp4" lang="\(sound.language)" segmentAlignment="true">
        \(sound.describes ? role : "")
        <SegmentTemplate initialization="sound/init.mp4" media="sound/$Number$.m4s"
        startNumber="FIRST" duration="2" timescale="1"/>
        <Representation id="s\(index)" codecs="mp4a.40.2" bandwidth="70000"
        audioSamplingRate="48000"/>
        </AdaptationSet>
        """
    }
    let numbers = files.keys.filter { $0.hasPrefix("v0/") }.compactMap {
      Int($0.dropFirst(3).prefix { $0 != "." })
    }
    let list = """
      <?xml version="1.0"?>
      <MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" minBufferTime="PT2S"
      profiles="urn:mpeg:dash:profile:isoff-live:2011" mediaPresentationDuration="PT8S"><Period>\(events)
      <AdaptationSet mimeType="video/mp4" segmentAlignment="true">
      <SegmentTemplate initialization="v0/init.mp4" media="v0/$Number$.m4s"
      startNumber="FIRST" duration="2" timescale="1"/>
      <Representation id="v" codecs="avc1.640028" width="320" height="180" bandwidth="300000"/>
      </AdaptationSet>\(sets.joined())</Period></MPD>
      """
    files["film.mpd"] = Data(
      list.replacing("FIRST", with: "\(try #require(numbers.min()))").utf8)
    return try await MediaServer(files)
  }

  /// The reader has one language of DASH at a time, and knows the names of the others.
  @Test func theLanguageOfDASHGoesOn() async throws {
    let server = try await dash([("en", false), ("fr", false)])
    let player = try await opened(server.url.appending(path: "film.mpd"))
    defer { player.close() }
    #expect(player.audioTracks.map(\.language) == ["en", "fr"])
    player.selectedAudioTrack = player.audioTracks[1]
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    let watch = Watch(player)
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.audioTracks.map(\.language) == ["en", "fr"])
    #expect(player.selectedAudioTrack?.language == "fr")
    #expect(player.classic?.media?.dash?.audioLanguage == "fr")
    let place = player.currentTime
    try await wait(player, "goes on") { player.currentTime > place + 0.3 }
    #expect(watch.end(), "\(watch.statuses)")
    player.selectedAudioTrack = player.audioTracks[0]
    try await wait(player, "plays the other") {
      player.classic?.media?.dash?.audioLanguage == "en"
    }
    #expect(player.selectedAudioTrack?.language == "en")
  }

  @Test func aSourceThatTheReaderCannotPlayGoesOn() async throws {
    let server = try await hidden()
    let player = try await opened(server.url.appending(path: "film"))
    defer { player.close() }
    player.play()
    try await wait(player, "plays") { player.currentTime > 1 }
    let watch = Watch(player)
    let layer = player.surface?.layer
    player.equalizer = .bass
    try await wait(player, "tries") { !player.canChangeSound }
    let place = player.currentTime
    try await wait(player, "goes on") { player.currentTime > place + 0.5 }
    #expect(watch.end() && watch.statuses == [.playing], "\(watch.statuses)")
    #expect(player.activeRoute == .engine && player.surface?.layer === layer)
    #expect(player.equalizer == .bass)
    // It does not try again.
    player.equalizer = .dialogue
    try await Task.sleep(for: .milliseconds(300))
    #expect(player.activeRoute == .engine && !player.canChangeSound)
  }

  @Test func aSourceThatTheReaderCannotPlayOpensWithoutTheChanges() async throws {
    let server = try await hidden()
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    player.equalizer = .bass
    var options = PlaybackOptions()
    options.start = 3
    let opening = Task {
      try await player.open(
        server.url.appending(path: "film"), options: options, autoplay: true)
    }
    try await wait(player, "begins") { player.status == .loading }
    let watch = Watch(player)
    try await opening.value
    #expect(player.activeRoute == .engine && !player.canChangeSound)
    #expect(player.routeFailure == nil)
    try await wait(player, "plays") { player.currentTime > 3.3 }
    #expect(watch.end(), "\(watch.statuses)")
  }

  @Test func aSourceThatIsNotThereSaysSo() async throws {
    let server = try await MediaServer { _ in .status(404) }
    let player = Player.undisturbed()
    defer { player.close() }
    player.equalizer = .bass
    let error = await #expect(throws: PlaybackError.self) {
      try await player.open(server.url.appending(path: "film.mp4"))
    }
    #expect(error?.reason == .refused(status: 404))
    #expect(player.status == .failed(try #require(error)))
  }

  /// Whether the engine or the reader opens it, the change is for this source.
  @Test(arguments: [false, true])
  func aChangeWhileTheSourceOpens(withReader: Bool) async throws {
    let data = try Data(contentsOf: try await film("eng"))
    let server = try await MediaServer { request in
      var response = MediaServer.Response.file(data, for: request)
      response.delay = .milliseconds(150)
      return response
    }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    if withReader { player.equalizer = .dialogue }
    var options = PlaybackOptions()
    options.start = 5
    let opening = Task {
      try await player.open(
        server.url.appending(path: "film.mov"), options: options, autoplay: true)
    }
    try await wait(player, "begins") { player.status == .loading }
    let watch = Watch(player)
    player.equalizer = .bass
    player.audioDelay = -0.1
    try await opening.value
    #expect(player.status != .loading && player.isPlaying)
    try await wait(player, "changes") {
      player.activeRoute == .reader && player.classic?.options.equalizer == .bass
        && player.classic?.options.audioDelay == -0.1
    }
    #expect(player.currentTime >= 5)
    let place = player.currentTime
    try await wait(player, "goes on") { player.currentTime > place + 0.3 }
    #expect(watch.end(), "\(watch.statuses)")
  }

  /// The reader can give up later, at something that only the engine knows.
  @Test func theRouteBeforeGoesOnIfTheReaderFails() async throws {
    let player = try await opened(try await film("eng", "eng"))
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
    player.receive(.status(.failed(PlaybackError(.unsupported, "a codec that it lacks"))))
    #expect(player.activeRoute == .engine && !player.canChangeSound)
    try await wait(player, "goes on") {
      player.status == .playing && player.currentTime > place + 0.3
    }
    #expect(player.currentTime < place + 2)
    #expect(player.selectedAudioTrack == player.audioTracks[1])
    #expect(watch.end(), "\(watch.statuses)")
  }

  @Test func afterTheEndItWaitsUntilItPlaysAgain() async throws {
    let player = try await opened(try await film("eng"))
    defer { player.close() }
    try await player.seek(to: 11.7)
    player.play()
    try await wait(player, "ends") { player.status == .ended }
    player.equalizer = .bass
    try await Task.sleep(for: .milliseconds(400))
    #expect(player.status == .ended && player.activeRoute == .engine)
    player.play()
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.currentTime < 3 && player.isPlaying && player.canChangeSound)
  }

  @Test func closingEndsTheHandover() async throws {
    let url = try await film("eng")
    var player: Player? = try await opened(url)
    player?.play()
    player?.equalizer = .bass
    await player?.shutdown()
    #expect(player?.status == .idle && player?.activeRoute == nil)
    // And a player that nobody keeps goes away, also in the middle of it.
    player = try await opened(url)
    player?.equalizer = .bass
    weak let last = player
    player = nil
    for _ in 0..<100 where last != nil { try await Task.sleep(for: .milliseconds(10)) }
    #expect(last == nil)
  }

  /// The writer of the system stores about two seconds of sound before the first picture.
  @Test func soundThatIsFarAheadDoesNotHoldThePicturesBack() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    var options = PlaybackOptions()
    options.route = .reader
    try await player.open(try await film("eng"), options: options)
    let route = try #require(player.route as? ClassicRoute)
    for time in [0.0, 7.3, 3.1] {
      try await player.seek(to: time)
      try await wait(player, "has a picture", seconds: 1) {
        route.player.progress.videoFrames > 0
      }
    }
    for step in 1...3 {
      let time = try #require(try await player.step(.forward))
      #expect(abs(time - 3.083 - Double(step) / 24) < 0.03, "\(time)")
    }
    player.play()
    try await wait(player, "plays") { player.currentTime > 4 }
    // A busy machine can be late once. Sound that holds the pictures back does it every time.
    var late = 0
    for _ in 0..<20 {
      let picture = try #require(route.player.progress.videoTimestamp)
      if picture <= player.currentTime { late += 1 }
      try await Task.sleep(for: .milliseconds(100))
    }
    #expect(late < 4)
    // The sound that waited is not lost, and comes in its order.
    let sound = try #require(route.player.progress.audioPresentationTime)
    #expect(sound > player.currentTime && sound < player.currentTime + 0.5, "\(sound)")
    try await wait(player, "ends") { player.status == .ended }
  }

  @Test func musicWithACoverGoesOn() async throws {
    let film = try await film("eng")
    let song = film.deletingLastPathComponent().appending(path: "song.m4a")
    try? FileManager.default.removeItem(at: song)
    let export = try #require(
      AVAssetExportSession(
        asset: AVURLAsset(url: film), presetName: AVAssetExportPresetAppleM4A))
    let cover = AVMutableMetadataItem()
    cover.identifier = .commonIdentifierArtwork
    cover.dataType = kCMMetadataBaseDataType_PNG as String
    let png = try #require(
      Data(
        base64Encoded:
          "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
      ))
    cover.value = png as NSData
    export.metadata = [cover]
    try await export.export(to: song, as: .m4a)
    let player = try await opened(song)
    defer { player.close() }
    #expect(player.info.artwork == png)
    player.play()
    try await wait(player, "plays") { player.currentTime > 0.5 }
    player.equalizer = .bass
    try await wait(player, "changes") { player.activeRoute == .reader }
    #expect(player.info.artwork == png)
    let place = player.currentTime
    try await wait(player, "goes on") { player.currentTime > place + 0.3 }
  }

  @Test func aFilmKeepsItsSixChannels() async throws {
    let deep = try #require(Bundle.module.url(forResource: "Deep", withExtension: "mkv"))
    for (url, channels) in [(deep, 6), (try await film("eng"), 2)] {
      let player = try await opened(url) { $0.route = .reader }
      defer { player.close() }
      player.play()
      try await wait(player, "sounds") { (player.classic?.progress.audioBuffers ?? 0) > 0 }
      #expect(player.classic?.progress.outputChannels == channels)
    }
  }

  @Test func theReaderCanStillLookForSilence() async throws {
    let player = try await opened(try await film("eng")) { $0.route = .reader }
    defer { player.close() }
    try await wait(player, "opens") { player.status == .paused }
    #expect(try await #require(player.classic).skipSilence() == nil)
  }

  @Test func theNameSaysThatASoundDescribesThePicture() throws {
    var track = MediaTrack(id: .init(kind: .audio, index: 0))
    track.language = "fr"
    let french = try #require(Locale.current.localizedString(forIdentifier: "fr"))
    #expect(track.name == french)
    track.describesVideo = true
    #expect(track.name == "\(french) (described)")
    track.label = "For the blind"
    #expect(track.name == "For the blind")
  }

  @Test func theNameSaysWhoMadeATrack() {
    let labels = MenuLabels(.current)
    var track = MediaTrack(id: .init(kind: .subtitles, index: 0))
    track.label = "English"
    track.isMachineGenerated = true
    #expect(track.name == "English (\(labels.generated))")
    track.isTranslation = true
    #expect(track.name.contains(labels.generated) && track.name.contains(labels.translation))
    track.label = "English, \(labels.generated), \(labels.translation)"
    #expect(track.name == track.label)
  }

  @Test func tracksAreComparedByTheirOrder() {
    func track(_ index: Int, _ language: String, describes: Bool = false) -> MediaTrack {
      var track = MediaTrack(id: .init(kind: .audio, index: index))
      track.language = language
      track.describesVideo = describes
      return track
    }
    let engine = [track(0, "en"), track(1, "en"), track(2, "fr")]
    let reader = [track(1, "eng"), track(2, "eng"), track(3, "fra")]
    #expect(reader.counterpart(of: engine[1], among: engine) == reader[1])
    #expect(reader.counterpart(of: engine[2], among: engine) == reader[2])
    // Another number of them says nothing about the order.
    let more = [track(1, "de"), track(2, "en", describes: true), track(3, "en"), track(4, "")]
    #expect(more.counterpart(of: engine[0], among: engine) == more[2])
    #expect(more.counterpart(of: engine[2], among: engine) == nil)
    #expect(more.counterpart(of: more[3], among: engine) == nil)
  }
}
