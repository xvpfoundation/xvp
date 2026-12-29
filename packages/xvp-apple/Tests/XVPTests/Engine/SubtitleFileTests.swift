import Foundation
import Testing

@testable import XVP

/// Subtitles that a source brings along as files.
@MainActor @Suite final class SubtitleFileTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private let player = Player.undisturbed()

  init() { player.isMuted = true }
  isolated deinit { player.close() }

  private static let words = Data("1\n00:00:00,000 --> 00:00:09,000\nHello\n\n".utf8)

  private func wait(_ reason: String, until isTrue: () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(20)
    while !isTrue() {
      guard ContinuousClock.now < deadline else { throw Stalled(description: reason) }
      try await Task.sleep(for: .milliseconds(5))
    }
  }

  @Test(arguments: [PlaybackRoute.engine, .reader], ["mkv", "mp4"])
  func twoLanguagesFromOneFilm(route: PlaybackRoute, format: String) async throws {
    let file = try #require(Bundle.module.url(forResource: "Bilingual", withExtension: format))
    var options = PlaybackOptions()
    options.route = route
    try await player.open(file, options: options)
    let tracks = player.subtitleTracks
    try #require(tracks.count == 2)
    player.selectedSubtitleTrack = tracks[0]
    try #require(player.availableSecondarySubtitles == [tracks[1]])
    player.secondarySubtitleTrack = tracks[1]
    // The reader draws the first language into each picture.
    func primary() -> String? { (player.classic?.activeCues ?? player.cues).first?.text }
    try await wait("both languages") {
      primary() == "One" && self.player.secondaryCues.first?.text == "Eins"
    }
    for step in 0..<9 {
      let later = step.isMultiple(of: 2)
      try await player.seek(to: later ? 3.5 : 0.5)
      try await wait("after a seek") {
        primary() == (later ? "Two" : "One")
          && self.player.secondaryCues.first?.text == (later ? "Zwei" : "Eins")
      }
    }
    player.secondarySubtitleDelay = 1
    try await wait("second language delayed") { self.player.secondaryCues.isEmpty }
    player.secondarySubtitleDelay = 0
    try await wait("second language back") { self.player.secondaryCues.first?.text == "Zwei" }
    player.secondarySubtitleTrack = nil
    #expect(player.secondaryCues.isEmpty)
    try await wait("first language remains") {
      self.player.classic?.options.secondSubtitle == nil && primary() == "Two"
    }
  }

  @Test(
    .enabled(if: ProcessInfo.processInfo.environment["XVP_CEA"] != nil), arguments: ["mp4", "ts"])
  func twoServicesFromThePicture(_ ext: String) async throws {
    let path = try #require(ProcessInfo.processInfo.environment["XVP_CEA"])
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(URL(filePath: path).appending(path: "services." + ext), options: options)
    try await wait("four services") { self.player.subtitleTracks.count == 4 }
    try await checkBothServices()
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_CEA"] != nil))
  func twoServicesFromOneStream() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["XVP_CEA"])
    let master = """
      #EXTM3U
      #EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="English",INSTREAM-ID="CC1"
      #EXT-X-MEDIA:TYPE=CLOSED-CAPTIONS,GROUP-ID="cc",NAME="French",INSTREAM-ID="SERVICE1"
      #EXT-X-STREAM-INF:BANDWIDTH=500000,CODECS="avc1.64001e,mp4a.40.2",CLOSED-CAPTIONS="cc"
      captions.m3u8
      """
    var files = ["master.m3u8": Data(master.utf8)]
    for name in ["captions.m3u8", "captions0.ts", "captions1.ts", "captions2.ts"] {
      files[name] = try Data(contentsOf: URL(filePath: path).appending(path: name))
    }
    let server = try await MediaServer(files)
    defer { withExtendedLifetime(server) {} }
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(server.url.appending(path: "master.m3u8"), options: options)
    try await checkBothServices()
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_CEA"] != nil))
  func twoPlaylistsKeepTheirOwnTime() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["XVP_CEA"])
    let master = """
      #EXTM3U
      #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="s",NAME="English",LANGUAGE="en",URI="one.m3u8"
      #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID="s",NAME="French",LANGUAGE="fr",URI="two.m3u8"
      #EXT-X-STREAM-INF:BANDWIDTH=500000,CODECS="avc1.64001e,mp4a.40.2",SUBTITLES="s"
      captions.m3u8
      """
    var files = ["master.m3u8": Data(master.utf8)]
    for name in ["captions.m3u8", "captions0.ts", "captions1.ts", "captions2.ts"] {
      files[name] = try Data(contentsOf: URL(filePath: path).appending(path: name))
    }
    for (name, word) in [("one", "Hello"), ("two", "Bonjour")] {
      files["\(name).m3u8"] = Data(
        "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\n\(name).vtt\n#EXT-X-ENDLIST\n".utf8)
      files["\(name).vtt"] = Data("WEBVTT\n\n00:00.000 --> 00:04.000\n\(word)\n".utf8)
    }
    let server = try await MediaServer(files)
    defer { withExtendedLifetime(server) {} }
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(server.url.appending(path: "master.m3u8"), options: options)
    try #require(player.subtitleTracks.count == 2)
    player.selectedSubtitleTrack = player.subtitleTracks[0]
    let french = try #require(player.availableSecondarySubtitles.first)
    player.secondarySubtitleTrack = french
    player.secondarySubtitleDelay = 1
    for at in [2.0, 0.5, 2.5] {
      try await player.seek(to: at)
      try await wait("two playlists at \(at)") {
        self.player.cues.first?.text == "Hello"
          && self.player.secondaryCues.first?.text == (at < 1 ? nil : "Bonjour")
      }
    }
  }

  @Test func choosingCaptionsAfterASilentSeekLeavesThePicturePaused() async throws {
    let file = try #require(Bundle.module.url(forResource: "Bilingual", withExtension: "mp4"))
    var movie = try Data(contentsOf: file)
    // Slow the film by 32 and use part of the encoder label to paint "Hi" once.
    for box in [44, 296, 2061, 2593] {
      let range = (box + 16)..<(box + 20)
      let scale = movie[range].reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
      try #require(scale == (box == 296 ? 16_000 : 1_000_000))
      withUnsafeBytes(of: (scale / 32).bigEndian) { movie.replaceSubrange(range, with: $0) }
    }
    let at = 3096
    var label = Data(movie[at..<(at + 20)])
    try #require(label.starts(with: [5, 255, 255, 107]))
    let paint: [UInt8] = [
      4, 17, 181, 0, 49, 71, 65, 57, 52, 3, 66, 255, 252, 148, 41, 252, 200, 233, 255,
    ]
    label[3] -= UInt8(paint.count)
    movie.replaceSubrange(at..<(at + paint.count + label.count), with: Data(paint) + label)
    let server = try await MediaServer(["silent.mp4": movie])
    defer { withExtendedLifetime(server) {} }
    var options = PlaybackOptions()
    options.route = .engine
    options.subtitleLanguages = []
    try await player.open(server.url.appending(path: "silent.mp4"), options: options)
    try await wait("caption service") { self.player.subtitleTracks.contains { $0.codec == "CC1" } }
    player.selectedSubtitleTrack = nil
    try await player.seek(to: 127)
    let before = await player.statistics().frames
    let cc = try #require(player.subtitleTracks.first { $0.codec == "CC1" })
    player.secondarySubtitleTrack = cc
    try await wait("the earlier screen") { self.player.secondaryCues.first?.text == "Hi" }
    #expect(abs(player.currentTime - 127) < 0.01)
    #expect(await player.statistics().frames == before)
    #expect(!player.isPlaying)
  }

  @Test func embeddedKaraokeCanBeTheSecondLanguage() async throws {
    let file = try #require(Bundle.module.url(forResource: "karaoke", withExtension: "mkv"))
    var options = PlaybackOptions()
    options.route = .engine
    options.subtitleLanguages = []
    try await player.open(file, options: options)
    player.selectedSubtitleTrack = try await player.addSubtitles(Self.words, label: "English")
    let track = try #require(player.availableSecondarySubtitles.first)
    player.secondarySubtitleTrack = track
    player.secondarySubtitleDelay = 0.25
    for at in [0.75, 2.75, 1.25, 3.5, 0.5] {
      try await player.seek(to: at)
      try await wait("karaoke at \(at)") {
        if at > 3.25 { return self.player.secondaryCues.isEmpty }
        let beat = self.player.secondaryCues.first?.frame?.karaoke.first
        return abs((beat?.progress ?? -1) - (at - 0.25) / 3) < 0.03
      }
      #expect(player.cues.first?.text == "Hello")
    }
  }

  @Test func movingSubtitlesFollowASeek() async throws {
    let script = #"""
      [Script Info]
      PlayResX: 400
      PlayResY: 200
      [Events]
      Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\move(0,0,400,200)\fad(1000,0)\kf200}Line
      """#
    let timeline = CaptionTimeline(try await XVPCue.parse(Data(script.utf8)))
    for at in [1.5, 2.5, 1.25] {
      let word = try #require(timeline.active(at: at).first)
      #expect(word.placement?.x == (at - 1) / 2)
      #expect(word.frame?.opacity == min(1, at - 1))
      #expect(word.frame?.karaoke.first?.progress == (at - 1) / 2)
    }
  }

  private func checkBothServices() async throws {
    let analog = try #require(player.subtitleTracks.first { $0.codec == "CC1" })
    let digital = try #require(player.subtitleTracks.first { $0.codec == "SERVICE1" })
    player.selectedSubtitleTrack = analog
    try #require(player.availableSecondarySubtitles.contains(digital))
    player.secondarySubtitleTrack = digital
    for at in [1.0, 3.2, 1.5] {
      try await player.seek(to: at)
      try await wait("broadcast text at \(at)") {
        self.player.cues.first?.text == (at == 3.2 ? nil : "Hello")
          && self.player.secondaryCues.first?.text == (at == 3.2 ? nil : "Bonjour")
      }
    }
  }

  @Test(arguments: ["Line21", "Teletext"])
  func recordedCaptionsInEitherLanguage(_ name: String) async throws {
    let ext = name == "Line21" ? "mp4" : "ts"
    let codec = name == "Line21" ? "eia_608" : "dvb_teletext"
    let file = try #require(Bundle.module.url(forResource: name, withExtension: ext))
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(file, options: options)
    let track = try #require(player.subtitleTracks.first { $0.codec == codec })
    try #require(player.availableSecondarySubtitles.contains(track))
    player.secondarySubtitleTrack = track
    try await player.seek(to: 1)
    try await wait("caption as second language") { self.player.secondaryCues.first?.text == "Hi" }
    player.selectedSubtitleTrack = track
    try await wait("caption as first language") { self.player.cues.first?.text == "Hi" }
    #expect(player.secondarySubtitleTrack == nil)
    try await player.seek(to: 2.5)
    try await wait("erased caption") { self.player.cues.isEmpty }
  }

  private func server() async throws -> MediaServer {
    var files = try await StreamMaker(duration: 3).files()
    files["en.srt"] = Self.words
    files["long.srt"] = Data(count: 3 << 20)
    return try await MediaServer(files)
  }

  private func source(_ server: MediaServer, _ subtitles: SubtitleFile...) -> MediaSource {
    var source = MediaSource(
      server.url.appending(path: "index.m3u8"), headers: ["Authorization": "secret"])
    source.subtitles = subtitles
    return source
  }

  private func options(_ languages: [String]) -> PlaybackOptions {
    var options = PlaybackOptions()
    options.subtitleLanguages = languages
    return options
  }

  @Test func olderFilesKeepTheirWordsAndTimes() async throws {
    let sami = "<SAMI><BODY><SYNC Start=1000><P>Café<SYNC Start=2500><P>&nbsp;</BODY></SAMI>"
    let scc = """
      Scenarist_SCC V1.0

      00:00:01:00\t9420 9420 9470 9470 c845 4c4c 4f80

      00:00:02:00\t942f 942f

      00:00:04:00\t942c 942c
      """
    let frame = 1001.0 / 30000
    let files: [(Data, String, Double, Double)] = [
      (Data("{1}{1}25\n{25}{75}Hello".utf8), "Hello", 1, 3),
      (try #require(sami.data(using: .windowsCP1252)), "Café", 1, 2.5),
      (Data(scc.utf8), "HELLO", 61 * frame, 121 * frame),
      (Data("[15][35]Goodbye".utf8), "Goodbye", 1.5, 3.5),
    ]
    for (data, text, start, end) in files {
      let cues = try await XVPCue.parse(data)
      #expect(cues.map(\.text) == [text])
      let cue = try #require(cues.first)
      #expect(abs(cue.start - start) < 0.0001)
      #expect(abs(cue.end - end) < 0.0001)
    }
  }

  @Test func aFileLoadsOnceSomebodyWantsIt() async throws {
    let server = try await server()
    let file = SubtitleFile(server.url.appending(path: "en.srt"), language: "eng")
    try await player.open(source(server, file), options: options([]))
    #expect(player.subtitleTracks.map(\.language) == ["en"])
    #expect(player.selectedSubtitleTrack == nil)
    #expect(!server.requests.contains { $0.path == "/en.srt" })
    player.selectedSubtitleTrack = player.subtitleTracks[0]
    try await wait("the words") { player.cues.map(\.text) == ["Hello"] }
    player.selectedSubtitleTrack = nil
    #expect(player.cues.isEmpty)
    player.selectedSubtitleTrack = player.subtitleTracks[0]
    #expect(player.cues.map(\.text) == ["Hello"])
    // It came once, with what signs in to the server.
    let requests = server.requests.filter { $0.path == "/en.srt" }
    #expect(requests.map { $0.headers["authorization"] } == ["secret"])
  }

  @Test func theSecondFileLoadsIndependentlyAndCanFailAlone() async throws {
    let server = try await server()
    let english = SubtitleFile(server.url.appending(path: "en.srt"), language: "en")
    let broken = SubtitleFile(server.url.appending(path: "long.srt"), language: "fr")
    try await player.open(source(server, english, broken), options: options([]))
    let words = Data("1\n00:00:00,000 --> 00:00:09,000\nHallo\n\n".utf8)
    player.selectedSubtitleTrack = try await player.addSubtitles(words, label: "Deutsch")
    player.secondarySubtitleTrack = player.subtitleTracks[0]
    try await wait("the second file") { player.secondaryCues.map(\.text) == ["Hello"] }
    player.secondarySubtitleTrack = player.subtitleTracks[1]
    try await wait("the failed file") { player.secondarySubtitleTrack == nil }
    #expect(player.cues.map(\.text) == ["Hallo"])
    player.secondarySubtitleTrack = player.subtitleTracks[0]
    #expect(player.secondaryCues.map(\.text) == ["Hello"])
    #expect(server.requests.count { $0.path == "/en.srt" } == 1)
  }

  @Test func aFileIsOnFromTheStartForWhoeverNeedsIt() async throws {
    let server = try await server()
    let folder = URL.temporaryDirectory.appending(path: "subtitles-\(UUID())")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    // On this device, although the stream is on a server.
    let german = folder.appending(path: "de.srt")
    try Self.words.write(to: german)
    try await player.open(
      source(
        server, SubtitleFile(server.url.appending(path: "en.srt"), language: "en"),
        SubtitleFile(german, language: "de", label: "Von mir")),
      options: options(["de"]))
    #expect(player.selectedSubtitleTrack?.label == "Von mir")
    try await wait("the words") { !player.cues.isEmpty }
    // The next source has its own.
    try await player.open(source(server), options: options(["de"]))
    #expect(player.subtitleTracks.isEmpty && player.selectedSubtitleTrack == nil)
    #expect(player.cues.isEmpty)
  }

  @Test func aFileThatNobodyCanReadIsNoTroubleForTheFilm() async throws {
    let server = try await server()
    let files = [
      server.url.appending(path: "missing.srt"), server.url.appending(path: "long.srt"),
      server.url.appending(path: "v0/index.m3u8"), URL(filePath: "/missing/film.srt"),
    ].map { SubtitleFile($0) }
    var source = source(server)
    source.subtitles = files
    var failures: [PlaybackError.Reason] = []
    let events = player.events
    let listening = Task {
      for await case .subtitlesFailed(_, let error) in events { failures.append(error.reason) }
    }
    defer { listening.cancel() }
    try await player.open(source, options: options([]))
    // Without a language and a label, the name of the file has to do.
    #expect(player.subtitleTracks.map(\.name) == ["missing", "long", "index", "film"])
    for (index, track) in player.subtitleTracks.enumerated() {
      player.selectedSubtitleTrack = track
      #expect(player.selectedSubtitleTrack == track)
      try await wait("failure \(index)") { failures.count == index + 1 }
      #expect(player.selectedSubtitleTrack == nil && player.status == .paused)
    }
    #expect(failures[0] == .refused(status: 404) && failures[3] == .missing)
    #expect(failures[1] == .unsupported && failures[2] == .unsupported, "\(failures)")
  }

  @Test func theNextItemOfAQueueHasItsFiles() async throws {
    let server = try await server()
    let file = SubtitleFile(server.url.appending(path: "en.srt"), language: "en")
    let queue = PlaybackQueue(
      [
        .init(source(server), options: options(["en"])),
        .init(source(server, file), options: options(["en"])),
      ], player: player)
    #expect(try await queue.next())
    try await wait("the next item") { queue.currentIndex == 1 }
    try await wait("the words") { !player.cues.isEmpty }
    #expect(player.selectedSubtitleTrack?.language == "en")
  }
}
