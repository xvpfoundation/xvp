import AVFoundation
import Synchronization
import Testing

@testable import XVP

/// Items that follow each other on the same outputs.
@Suite @MainActor final class QueueTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private let folder = URL.temporaryDirectory.appending(path: "queue-\(UUID())")
  private let player = Player.undisturbed()

  init() throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    player.isMuted = true
  }

  isolated deinit {
    player.close()
    try? FileManager.default.removeItem(at: folder)
  }

  // MARK: Helpers

  /// The tone of this film ends where it begins, so it goes on if the film plays again.
  private static let length = 3.2

  private func film(
    _ name: String, length: Double = QueueTests.length, soundRate: Double = 48_000,
    sounds: [String] = ["eng"]
  ) async throws -> URL {
    let url = folder.appending(path: name)
    try await StreamMaker(
      duration: length, soundRate: soundRate, packsSound: url.pathExtension != "mov"
    )
    .film(sounds: sounds, to: url)
    return url
  }

  private func fixture(_ name: String, _ kind: String) throws -> URL {
    try #require(Bundle.module.url(forResource: name, withExtension: kind))
  }

  private func queue(_ urls: [URL]) -> PlaybackQueue {
    PlaybackQueue(urls.map { PlaybackQueue.Item($0) }, player: player)
  }

  private func wait(_ reason: String, seconds: Double = 20, until isTrue: () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while !isTrue() {
      guard ContinuousClock.now < deadline else {
        throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime)")
      }
      try await Task.sleep(for: .milliseconds(2))
    }
  }

  /// Wait until so much is left of the item that plays.
  private func wait(untilLeft seconds: Double) async throws {
    try await wait("\(seconds) s before the end") {
      guard let duration = player.duration, player.status == .playing else { return false }
      return duration - player.currentTime < seconds
    }
  }

  /// What the clock of the outputs did in the meantime.
  private struct Stretch {
    let clock: AVSampleBufferRenderSynchronizer
    let wall = CMClockGetTime(CMClockGetHostTimeClock())
    let media: CMTime

    @MainActor init(_ player: Player) throws {
      clock = try #require((player.route as? EngineRoute)?.stage.pipeline.clock)
      media = clock.currentTime()
    }

    /// How long it did not run, in seconds.
    @MainActor func standstill(rate: Double = 1) -> Double {
      let elapsed = (CMClockGetTime(CMClockGetHostTimeClock()) - wall).seconds
      return elapsed - (clock.currentTime() - media).seconds / rate
    }
  }

  // MARK: Without a gap

  @Test func aFilmFollowsWithoutAGap() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url, url])
    let events = player.events
    let statuses = Task {
      var all: [PlaybackStatus] = []
      for await case .statusChanged(let status) in events {
        all.append(status)
        if status == .ended { break }
      }
      return all
    }
    #expect(try await queue.next())
    try await wait("plays") { player.currentTime > 0.3 }
    let stretch = try Stretch(player)
    for index in 1...2 {
      try await wait("item \(index)") { queue.currentIndex == index }
      #expect(player.status == .playing && player.isPlaying)
      // The item before was over at three seconds.
      #expect(player.currentTime < 1, "\(player.currentTime)")
      #expect(abs((player.duration ?? 0) - Self.length) < 0.1)
      #expect(stretch.standstill() < 0.01, "\(stretch.standstill())")
      let theater = try Theater(player)
      try await wait("a picture") { player.currentTime > 0.8 }
      try await expectPicture()
      theater.close()
    }
    try await wait("ends") { player.status == .ended }
    #expect(queue.currentIndex == 2)
    #expect(await statuses.value == [.playing, .ended])
  }

  @Test func theStatisticsAreAboutTheItemThatPlays() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url])
    #expect(try await queue.next())
    try await wait("the next item") { queue.currentIndex == 1 }
    try await wait("plays") { player.currentTime > 0.5 }
    let statistics = await player.statistics()
    #expect(try #require(statistics.startDelay) < .seconds(0.1))
    #expect(statistics.played > .seconds(0.3) && statistics.played < .seconds(2))
    // The layer has some pictures before their time, but not those of the first item.
    let all = Int(Self.length * 24)
    #expect(statistics.frames > 0 && statistics.frames <= all, "\(statistics.frames)")
    try await wait("the end") { player.status == .ended }
    #expect(await player.statistics().frames == all)
    // Whoever skips does not wait for the pictures that the layer has.
    #expect(try await queue.previous())
    try await wait(untilLeft: 1)
    #expect(try await queue.next())
    let skipped = await player.statistics().frames
    #expect(skipped < 45, "\(skipped)")
    try await player.open(url)
    let frames = await player.statistics().frames
    #expect(frames < all / 2, "\(frames)")
  }

  /// One from a server is not ready before the end, and opens again otherwise.
  @Test(arguments: [false, true])
  func anItemThatIsAloneRepeatsFromItsStart(isRemote: Bool) async throws {
    let url = try await film("a.mp4")
    let data = try Data(contentsOf: url)
    let server = try await MediaServer { .file(data, for: $0, type: "video/mp4") }
    var options = PlaybackOptions()
    options.start = 2
    let queue = PlaybackQueue(
      [.init(MediaSource(isRemote ? server.url.appending(path: "a.mp4") : url), options: options)],
      player: player)
    queue.repetition = .all
    #expect(try await queue.next())
    #expect(player.currentTime > 1.9)
    try await wait("begins again") { player.status == .playing && player.currentTime < 1.9 }
    #expect(player.currentTime < 0.5, "\(player.currentTime)")
    // A change of the item is worth another opening.
    queue.items[0].options.start = 1
    try await wait("the end") { player.currentTime > 2.8 }
    try await wait("begins with the change") { player.status == .playing && player.currentTime < 2 }
    #expect(player.currentTime > 0.9, "\(player.currentTime)")
  }

  /// The picture on the screen belongs to the position in the item.
  private func expectPicture() async throws {
    let layer = try #require(player.surface?.layer as? AVSampleBufferDisplayLayer)
    let level = Int(try PlayerEngineTests.gray(layer))
    let expected = Int(StreamMaker.level(at: player.currentTime))
    #expect(abs(level - expected) <= 2, "\(level), not \(expected)")
  }

  /// With a delay, the sound of each item is that much later or earlier than its pictures.
  @Test(.serialized, arguments: [0, -0.2, 0.15])
  func theSoundGoesOnWithoutAClick(delay: TimeInterval) async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url, url])
    let heard = Heard()
    player.audioDelay = delay
    // Other tests play as well.
    #expect(try await queue.next())
    let clock = try #require((player.route as? EngineRoute)?.stage.pipeline.clock)
    let observer = UUID()
    Outputs.soundObservers.withLock {
      $0[observer] = { if $1 === clock { heard.add($0, on: clock) } }
    }
    defer { Outputs.soundObservers.withLock { $0[observer] = nil } }
    // From here on every sample is seen again.
    try await player.seek(to: 0)
    try await wait("the last item") { queue.currentIndex == 2 && player.currentTime > 0.5 }
    let samples = heard.samples(from: delay)
    let times = samples.map { ($0.outputPresentationTimeStamp, $0.outputDuration) }
    try #require(times.last!.0.seconds > 2 * Self.length)
    for (last, next) in zip(times, times.dropFirst()) {
      let hole = (next.0 - (last.0 + last.1)).seconds
      #expect(abs(hole) < 1.5 / 48_000, "\(hole) s at \(next.0.seconds)")
    }
    #expect(heard.reserve > 0.1, "\(heard.reserve) s")
    // What lies before the start of the first one is a rest of the encoder.
    let early = try (delay - #require(times.first).0.seconds) * 48_000
    let sound = Array(try heard.decoded(samples).dropFirst(Int(early.rounded())))
    let count = Int(Self.length * 48_000)
    let (second, third) = (sound[count..<2 * count], sound[(2 * count)...])
    #expect(third.count > 10_000 && zip(second, third).allSatisfy { abs($0 - $1) < 0.0001 })
    // The tone is as loud at the border as anywhere else, and does not jump. It takes steps
    // of 0.002, and the encoder is not exact at its ends.
    for border in [count, 2 * count] {
      let near = Array(sound[border - 1100..<border + 1100])
      for start in stride(from: 0, to: near.count, by: 110) {
        let peak = near[start..<start + 110].map(abs).max() ?? 0
        #expect(peak > 0.025 && peak < 0.035, "\(peak) at \(start - 1100) from the border")
      }
      let steps = zip(near, near.dropFirst()).map { abs($1 - $0) }
      #expect(steps.max()! < 0.005, "\(steps.max()!)")
    }
  }

  /// The samples that an output got.
  private final class Heard: Sendable {
    private struct Sample: @unchecked Sendable { let buffer: CMSampleBuffer }
    private let all = Mutex<[Sample]>([])

    /// How long before its time the latest sample came, while the clock ran.
    var reserve: Double { least.withLock(\.self) }
    private let least = Mutex(Double.infinity)

    func add(_ sample: CMSampleBuffer, on clock: AVSampleBufferRenderSynchronizer) {
      all.withLock { $0.append(Sample(buffer: sample)) }
      let left = (sample.outputPresentationTimeStamp - clock.currentTime()).seconds
      if clock.rate > 0, left < 5 { least.withLock { $0 = min($0, left) } }
    }

    /// Those since the last seek, which went to where the sound begins.
    func samples(from beginning: Double) -> [CMSampleBuffer] {
      let all = all.withLock { $0.map(\.buffer) }
      let end = beginning + 0.001
      let start = all.lastIndex { $0.outputPresentationTimeStamp.seconds < end } ?? 0
      return Array(all[start...])
    }

    /// One channel, as a renderer would play it.
    func decoded(_ samples: [CMSampleBuffer]) throws -> [Float] {
      var sound: [Float] = []
      var converter: AVAudioConverter?
      for sample in samples {
        let format = AVAudioFormat(cmAudioFormatDescription: try #require(sample.formatDescription))
        let plain = try #require(
          AVAudioFormat(
            standardFormatWithSampleRate: format.sampleRate, channels: format.channelCount))
        let starts = sample.attachments[.resetDecoderBeforeDecoding] != nil
        if starts || converter == nil {
          converter = AVAudioConverter(from: format, to: plain)
          converter?.primeMethod = .none
        }
        let bytes = try #require(sample.dataBuffer).dataBytes()
        let packets = try sample.audioStreamPacketDescriptions()
        let input = AVAudioCompressedBuffer(
          format: format, packetCapacity: UInt32(packets.count),
          maximumPacketSize: Int(packets.map(\.mDataByteSize).max() ?? 0))
        bytes.withUnsafeBytes { input.data.copyMemory(from: $0.baseAddress!, byteCount: $0.count) }
        input.byteLength = UInt32(bytes.count)
        input.packetCount = UInt32(packets.count)
        for (index, packet) in packets.enumerated() {
          input.packetDescriptions?[index] = packet
        }
        let room = UInt32(packets.count * 1024)
        let output = try #require(AVAudioPCMBuffer(pcmFormat: plain, frameCapacity: room))
        var isGiven = false
        var failure: NSError?
        converter?.convert(to: output, error: &failure) { _, status in
          status.pointee = isGiven ? .noDataNow : .haveData
          defer { isGiven = true }
          return isGiven ? nil : input
        }
        if let failure { throw failure }
        let samples = UnsafeBufferPointer(
          start: output.floatChannelData![0], count: Int(output.frameLength))
        let first = Int(
          ((sample.outputPresentationTimeStamp - sample.presentationTimeStamp).seconds
            * format.sampleRate).rounded())
        let count = Int((sample.outputDuration.seconds * format.sampleRate).rounded())
        sound += samples.dropFirst(first).prefix(count)
      }
      return sound
    }
  }

  @Test func aSlowServerMakesNoGap() async throws {
    let data = try Data(contentsOf: try await film("a.mp4", length: 5))
    let server = try await MediaServer { request in
      var response = MediaServer.Response.file(data, for: request)
      response.delay = .milliseconds(50)
      return response
    }
    let queue = queue([server.url.appending(path: "a.mp4"), server.url.appending(path: "b.mp4")])
    #expect(try await queue.next())
    try await wait("plays") { player.currentTime > 0.3 }
    let stretch = try Stretch(player)
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.3 }
    #expect(stretch.standstill() < 0.01, "\(stretch.standstill())")
  }

  /// Another container, another rate of the sound, another size of the picture, and streams.
  enum Entry: CaseIterable { case prepared, opened, alone }

  /// The connection carries every quality, and the first stream finds that out.
  @Test(arguments: Entry.allCases)
  func theNextStreamBeginsInAQualityThatFits(_ entry: Entry) async throws {
    let sizes = [(320, 180), (640, 360), (1280, 720)].map { CGSize(width: $0, height: $1) }
    let files = try await StreamMaker(duration: 24, sizes: sizes).files()
    let server = try await MediaServer { request in
      let path = String(request.path.dropFirst(3))
      guard let file = files[path] else { return .status(404) }
      let type = path.hasSuffix("m3u8") ? "application/vnd.apple.mpegurl" : "video/mp4"
      var response = MediaServer.Response.file(file, for: request, type: type)
      response.speed = 4_000_000
      return response
    }
    let urls = ["a", "b"].map { server.url.appending(path: "\($0)/index.m3u8") }
    let queue = queue(entry == .alone ? [urls[1]] : urls)
    var options = PlaybackOptions()
    // Whoever is near the end has the next one ready.
    if entry == .prepared { options.start = 16 }
    queue.items[0].options = options
    #expect(try await queue.next())
    if entry != .alone {
      try await wait("knows the connection") { player.currentTime > (options.start ?? 0) + 2 }
      if entry == .prepared {
        try await wait("the next item") { queue.currentIndex == 1 }
      } else {
        #expect(try await queue.next())
      }
    }
    try await wait("plays") { player.status == .playing && player.currentTime > 0.5 }
    let segments = server.requests.map(\.path).filter { $0.hasPrefix("/b/v") }
      .filter { $0.hasSuffix(".m4s") }
    let first = try #require(segments.first)
    #expect(first.hasPrefix(entry == .alone ? "/b/v0/" : "/b/v2/"), "\(first)")
  }

  @Test func differentKindsFollowEachOther() async throws {
    let server = try await MediaServer(await StreamMaker(duration: 4).files())
    let stream = server.url.appending(path: "index.m3u8")
    let silent = try await film("silent.mp4", sounds: [])
    let other = try await film("other.mp4", soundRate: 44_100)
    let plain = try await film("plain.mp4")
    let clip = try fixture("Clip", "mp4")
    let mkv = try fixture("Tracks", "mkv")
    for (first, second) in [
      (clip, mkv), (plain, other), (other, plain), (stream, clip), (clip, stream),
      (silent, plain), (plain, silent),
    ] {
      let name = Comment("\(first.lastPathComponent) to \(second.lastPathComponent)")
      let queue = queue([first, second])
      #expect(try await queue.next())
      let start = try #require(player.duration) - 1.2
      try await player.seek(to: start)
      try await wait("plays") { player.currentTime > start + 0.2 }
      let stretch = try Stretch(player)
      try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.5 }
      #expect(stretch.standstill() < 0.01, name)
      #expect(player.status == .playing, name)
      let end = try #require(player.duration)
      try await player.seek(to: end - 0.3)
      try await wait("ends") { player.status == .ended }
      #expect(abs(player.currentTime - end) < 0.1, name)
      player.close()
    }
  }

  @Test func itFollowsAtTwiceTheSpeed() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url])
    player.rate = 2
    #expect(try await queue.next())
    try await wait("plays") { player.currentTime > 0.3 }
    let stretch = try Stretch(player)
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 1 }
    #expect(stretch.standstill(rate: 2) < 0.01, "\(stretch.standstill(rate: 2))")
    #expect(player.rate == 2 && player.route?.actualRate == 2)
  }

  // MARK: What a viewer does

  @Test func aSeekGoesToTheItemThatPlays() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url])
    #expect(try await queue.next())
    // The outputs have the next item already.
    try await wait(untilLeft: 0.3)
    try await player.seek(to: 1)
    #expect(queue.currentIndex == 0 && abs(player.currentTime - 1) < 0.2)
    try await wait("plays again") { player.currentTime > 1.3 }
    let back = try Stretch(player)
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.3 }
    #expect(back.standstill() < 0.01, "\(back.standstill())")
    // After the border the beginning is that of the next one.
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 0)
    #expect(queue.currentIndex == 1 && player.currentTime < 0.2)
    try await player.seek(to: 2)
    #expect(abs(player.currentTime - 2) < 0.2)
    try await wait("a picture") { player.currentTime > 2.3 }
    try await expectPicture()
    try await wait("ends") { player.status == .ended }
    #expect(abs(player.currentTime - Self.length) < 0.1)
  }

  /// A clock that starts waits for every output that it has, now and then forever.
  @Test func aSilentFilmDoesNotWaitForTheSoundBeforeIt() async throws {
    let queue = queue([
      try await film("a.mp4", length: 1.6), try await film("silent.mp4", sounds: []),
    ])
    #expect(try await queue.next())
    let clock = try #require((player.route as? EngineRoute)?.stage.pipeline.clock)
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.3 }
    #expect(clock.renderers.count == 2)
    try await player.seek(to: 2)
    try await wait("goes on") { player.currentTime > 2.2 }
    #expect(clock.renderers.count == 1)
  }

  /// The outputs have the beginning of the next item long before its turn, also one that had
  /// nothing to play until then.
  @Test func theSoundAfterASilentFilmBeginsWithTheFilm() async throws {
    let queue = queue([try await film("silent.mp4", sounds: []), try await film("a.mp4")])
    let heard = Mutex<[(sample: Double, clock: Double)]>([])
    let observer = UUID()
    let pipeline = Mutex<AVSampleBufferRenderSynchronizer?>(nil)
    Outputs.soundObservers.withLock {
      $0[observer] = { sample, clock in
        guard clock === pipeline.withLock({ $0 }) else { return }
        let time = sample.outputPresentationTimeStamp.seconds
        heard.withLock { $0.append((time, clock.currentTime().seconds)) }
      }
    }
    defer { Outputs.soundObservers.withLock { $0[observer] = nil } }
    #expect(try await queue.next())
    let route = try #require(player.route as? EngineRoute)
    pipeline.withLock { $0 = route.stage.pipeline.clock }
    // What was too early for this observer comes again.
    try await player.seek(to: 0.5)
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.3 }
    let first = try #require(heard.withLock { $0.last { $0.sample < Self.length + 0.01 } })
    #expect(abs(first.sample - Self.length) < 0.05, "\(first.sample)")
    #expect(first.clock < first.sample - 0.5, "\(first.clock)")
  }

  @Test func theFirstPictureAfterASongComesWithTheFilm() async throws {
    let song = folder.appending(path: "song.m4a")
    let film = try await film("a.mp4")
    let export = try #require(
      AVAssetExportSession(
        asset: AVURLAsset(url: film), presetName: AVAssetExportPresetAppleM4A))
    try await export.export(to: song, as: .m4a)
    let queue = queue([song, film])
    #expect(try await queue.next())
    #expect(player.pictureSize == nil)
    let theater = try Theater(player)
    defer { theater.close() }
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.6 }
    try await expectPicture()
  }

  @Test func aPauseAtTheBorderStaysAPause() async throws {
    let url = try await film("a.mp4", length: 1.6)
    // It can come before, at and after the change.
    for left in [0.03, 0.015, 0.005, 0.001, 0] {
      let queue = queue([url, url])
      #expect(try await queue.next())
      // A poll can miss the last millisecond. Never wait for the end of the second item.
      try await wait("the first change") {
        if queue.currentIndex == 1 { return true }
        guard left > 0, let duration = player.duration, player.status == .playing else {
          return false
        }
        return duration - player.currentTime < left
      }
      #expect(queue.currentIndex == 0 || player.currentTime < 0.3)
      player.pause()
      try await wait("pauses") { player.status == .paused }
      try await Task.sleep(for: .milliseconds(200))
      let time = player.currentTime
      #expect(player.status == .paused && !player.isPlaying && player.route?.actualRate == 0)
      try await Task.sleep(for: .milliseconds(100))
      #expect(player.currentTime == time)
      player.play()
      try await wait("the next item") {
        queue.currentIndex == 1 && player.currentTime > 0.3 && player.status == .playing
      }
      player.close()
    }
  }

  @Test func aQueueThatChangesInTheLastMomentPlaysWhatItSays() async throws {
    let first = try await film("a.mp4")
    let old = try await film("b.mp4", length: 5)
    let new = try await film("c.mp4", length: 2)
    let queue = queue([first, old])
    #expect(try await queue.next())
    try await wait(untilLeft: 0.4)
    queue.items[1] = .init(new)
    try await wait("the new item") { queue.currentIndex == 1 }
    try await wait("the new item") { player.currentTime > 0.2 }
    #expect(abs((player.duration ?? 0) - 2) < 0.1)
    // The same item can also get another source.
    queue.items.append(.init(old))
    try await wait(untilLeft: 0.4)
    queue.items[2].source = MediaSource(first)
    try await wait("the last item") { queue.currentIndex == 2 && player.currentTime > 0.2 }
    #expect(abs((player.duration ?? 0) - Self.length) < 0.1)
    try await wait(untilLeft: 0.4)
    queue.items.append(.init(old))
    try await wait(untilLeft: 0.2)
    queue.items.removeLast()
    try await wait("ends") { player.status == .ended }
    #expect(queue.currentIndex == 2 && abs(player.currentTime - Self.length) < 0.1)
  }

  /// The clock passes the border while the main thread is busy.
  private func missTheBorder() async throws {
    try await wait(untilLeft: 0.06)
    let duration = try #require(player.duration)
    func work() { Thread.sleep(forTimeInterval: 0.15) }
    work()
    #expect(player.currentTime > duration)
  }

  enum Change: CaseIterable {
    case replace, remove, removeLast, stop, repeats, section, sound, plainSound, delay
  }

  @Test(.serialized, arguments: Change.allCases)
  func aChangeRightAfterTheBorderStopsNothing(change: Change) async throws {
    let url = try await film(change == .plainSound ? "a.mov" : "a.mp4", length: 1.6)
    let new = try await film("c.mp4", length: 2)
    let queue = queue(change == .removeLast ? [url, url] : [url, url, new])
    #expect(try await queue.next())
    try await missTheBorder()
    #expect(queue.currentIndex == 0)
    var index: Int? = 1
    var duration: Double? = 1.6
    switch change {
    case .replace:
      queue.items[1] = .init(new)
      duration = 2
    case .remove:
      queue.items.remove(at: 1)
      duration = 2
    case .removeLast:
      queue.items.removeLast()
      (index, duration) = (nil, nil)
    // It has begun already.
    case .stop: queue.advancesAutomatically = false
    case .repeats:
      queue.repetition = .one
      index = 0
    case .section: player.repeatedSection = 0.5...1.5
    case .sound, .plainSound: player.equalizer = .bass
    case .delay: player.audioDelay = 0.1
    }
    try await wait("\(change)") {
      queue.currentIndex == index && player.duration.map { abs($0 - (duration ?? 0)) < 0.1 } ?? true
    }
    if index == nil {
      #expect(player.status == .idle)
      return
    }
    let begin = player.currentTime
    try await wait("\(change) goes on") { player.currentTime > min(begin + 0.2, 1.4) }
    #expect(player.isPlaying && queue.currentIndex == index)
    if change == .plainSound { try await wait("the reader") { player.activeRoute == .reader } }
    if change == .sound {
      #expect(player.activeRoute == .engine)
      #expect(player.canChangeSound)
      #expect(player.equalizer == .bass)
    }
  }

  @Test func aSeekBackLetsGoOfTheNextItem() async throws {
    let data = try Data(contentsOf: try await film("b.mp4"))
    let server = try await MediaServer { .file(data, for: $0) }
    let next = server.url.appending(path: "b.mp4")
    let queue = queue([try await film("a.mp4", length: 14), next])
    #expect(try await queue.next())
    try await player.seek(to: 5)
    try await wait("prepares") { !server.requests.isEmpty }
    try await player.seek(to: 0)
    try await Task.sleep(for: .milliseconds(300))
    let count = server.requests.count
    // Nobody needs the new one yet.
    queue.items[1] = .init(next)
    try await Task.sleep(for: .milliseconds(500))
    #expect(server.requests.count == count)
    try await player.seek(to: 12)
    let stretch = try Stretch(player)
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.3 }
    #expect(server.requests.count > count)
    #expect(stretch.standstill() < 0.1, "\(stretch.standstill())")
  }

  @Test func aQueueThatShouldStopStops() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url])
    #expect(try await queue.next())
    try await wait(untilLeft: 0.4)
    queue.advancesAutomatically = false
    try await wait("ends") { player.status == .ended }
    try await Task.sleep(for: .milliseconds(200))
    #expect(queue.currentIndex == 0 && player.status == .ended)
    #expect(try await queue.next())
    #expect(queue.currentIndex == 1 && player.currentTime < 0.3)
  }

  @Test func whoSkipsInTheLastMomentGetsTheNextItemAtOnce() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url, url])
    #expect(try await queue.next())
    for (index, left) in [(1, 1.5), (2, 0.1)] {
      // This can come so late that the next item is there by itself.
      try await wait("the last moment") {
        queue.currentIndex == index || Self.length - player.currentTime < left
      }
      if queue.currentIndex != index { #expect(try await queue.next()) }
      #expect(queue.currentIndex == index && player.currentTime < 1, "\(player.currentTime)")
      let begin = player.currentTime
      try await wait("plays") { player.currentTime > begin + 0.3 }
      #expect(player.status == .playing && queue.currentIndex == index)
    }
  }

  /// The next item takes over by itself, and the viewer asks for it before the main actor
  /// hears of that.
  @Test(.serialized, arguments: 0..<6)
  func whoSkipsWhileTheNextItemTakesOverGetsThatOne(turns: Int) async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url, url])
    #expect(try await queue.next())
    try await wait(untilLeft: 0.1)
    let clock = try #require((player.route as? EngineRoute)?.stage.pipeline.clock)
    while clock.currentTime().seconds < Self.length + 0.1 { usleep(1000) }
    // Some of the word can be here already.
    for _ in 0..<turns { await Task.yield() }
    let index = queue.currentIndex
    #expect(try await queue.next())
    #expect(queue.currentIndex == index.map { $0 + 1 } && player.currentTime < 0.6)
    let begin = player.currentTime
    try await wait("plays") { player.currentTime > begin + 0.3 }
    #expect(player.status == .playing)
  }

  /// The outputs get the first pictures of the next item early, and refuse each of them.
  @Test func aNextItemThatCannotBeDecodedDisturbsNothing() async throws {
    let queue = queue([try await film("a.mp4"), try fixture("Camera", "mov")])
    let events = player.events
    let statuses = Task {
      var all: [PlaybackStatus] = []
      for await case .statusChanged(let status) in events {
        all.append(status)
        if status == .ended { break }
      }
      return all
    }
    #expect(try await queue.next())
    try await wait("plays") { player.currentTime > 0.3 }
    let stretch = try Stretch(player)
    try await wait(untilLeft: 0.05)
    #expect(stretch.standstill() < 0.05, "\(stretch.standstill())")
    #expect(await statuses.value == [.playing, .ended])
    try await wait("the next item") {
      queue.currentIndex == 1 && player.activeRoute == .reader && player.status == .playing
    }
  }

  @Test func aNextItemThatIsMissingFailsAtItsTurn() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, folder.appending(path: "nothing.mp4")])
    #expect(try await queue.next())
    try await wait(untilLeft: 0.2)
    #expect(player.status == .playing && queue.currentIndex == 0)
    try await wait("fails") {
      if case .failed = player.status { true } else { false }
    }
    #expect(queue.currentIndex == 1)
  }

  @Test func aLiveShowAfterAFilmIsNotLate() async throws {
    let files = try await StreamMaker(duration: 60).files()
    let begin = ContinuousClock.now
    // A window of 12 s that moves.
    let server = try await MediaServer(files) { request, response in
      var lines = String(decoding: response.body, as: UTF8.self).split(separator: "\n")
      guard request.path.hasSuffix(".m3u8"),
        let list = lines.firstIndex(where: { $0.hasPrefix("#EXTINF") })
      else { return response }
      let first = Int((ContinuousClock.now - begin) / .seconds(2))
      let window = lines[(list + 2 * first)...].prefix(12)
      lines = lines[..<list].filter { !$0.hasPrefix("#EXT-X-PLAYLIST-TYPE") }
      lines.append("#EXT-X-MEDIA-SEQUENCE:\(first)")
      var live = response
      live.body = Data((lines + window).joined(separator: "\n").utf8)
      return live
    }
    let show = server.url.appending(path: "index.m3u8")
    func distance() async throws -> Double {
      try await wait("the show") { player.isLive && player.status == .playing }
      try await Task.sleep(for: .milliseconds(500))
      return try #require(player.timeline).liveEdge - player.currentTime
    }
    try await player.open(show, autoplay: true)
    let alone = try await distance()
    let queue = queue([try await film("a.mp4", length: 8), show])
    #expect(try await queue.next())
    try await wait("the show") { queue.currentIndex == 1 }
    let after = try await distance()
    #expect(after < alone + 2.5, "\(after) s, not \(alone) s")
  }

  @Test func aMutedPlayerStaysMutedInTheBreaksOfTheNextItem() async throws {
    var files = try await StreamMaker(duration: 4).files()
    for (name, data) in try await StreamMaker(duration: 2).files() { files["ad/\(name)"] = data }
    let server = try await MediaServer(files) { request, response in
      guard request.path.hasPrefix("/v"), request.path.hasSuffix("index.m3u8") else {
        return response
      }
      var changed = response
      let ad = """
        #EXT-X-DATERANGE:CLASS="com.apple.hls.interstitial",ID="one",\
        START-DATE="2026-12-24T04:00:01Z",\
        X-ASSET-URI="http://\(request.headers["host"] ?? "")/ad/index.m3u8"
        #EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z
        #EXT-X-MAP
        """
      let list = String(decoding: response.body, as: UTF8.self).replacing("#EXT-X-MAP", with: ad)
      changed.body = Data(list.utf8)
      return changed
    }
    let queue = queue([try await film("a.mp4"), server.url.appending(path: "index.m3u8")])
    #expect(try await queue.next())
    // One change comes before the next item is there, and one after that.
    player.volume = 0.5
    try await wait("prepares") { server.requests.contains { $0.path.hasSuffix(".m4s") } }
    player.volume = 0.25
    try await wait("the break") { queue.currentIndex == 1 && player.overlay != nil }
    #expect(player.overlay?.isMuted == true && player.overlay?.volume == 0.25)
  }

  @Test func thePicturesOfSubtitlesComeWithTheNextItem() async throws {
    var data = try Data(contentsOf: fixture("sup", "mkv"))
    let unknown = Data([0x22, 0xb5, 0x9c, 0x83] + "und".utf8)
    let language = try #require(data.lastRange(of: unknown))
    data.replaceSubrange(language.suffix(3), with: "eng".utf8)
    let url = folder.appending(path: "sup.mkv")
    try data.write(to: url)
    var options = PlaybackOptions()
    options.subtitleLanguages = ["en"]
    let queue = PlaybackQueue(
      [.init(try await film("a.mp4")), .init(MediaSource(url), options: options)], player: player)
    #expect(try await queue.next())
    try await wait("the next item") { queue.currentIndex == 1 }
    #expect(player.selectedSubtitleTrack?.codec == "hdmv_pgs_subtitle")
    #expect(player.activeRoute == .engine)
  }

  @Test func anItemRepeatsWithItsTracks() async throws {
    let url = try await film("a.mp4", sounds: ["eng", "deu"])
    let queue = queue([url, url])
    queue.repetition = .one
    #expect(try await queue.next())
    let german = try #require(player.audioTracks.last)
    player.selectedAudioTrack = german
    let words = Data("1\n00:00:00,100 --> 00:00:03,000\nHello\n".utf8)
    player.selectedSubtitleTrack = try await player.addSubtitles(words, label: "Own")
    try await wait("plays") { player.currentTime > 0.5 }
    let stretch = try Stretch(player)
    for _ in 0..<2 {
      try await wait("the end") { player.currentTime > 2.5 }
      try await wait("the beginning") { player.currentTime < 1 }
      #expect(queue.currentIndex == 0 && player.selectedAudioTrack?.id == german.id)
      #expect(player.subtitleTracks.count == 1 && player.selectedSubtitleTrack != nil)
    }
    #expect(stretch.standstill() < 0.01, "\(stretch.standstill())")
    try await wait("words") { player.cues.isEmpty == false }
    queue.repetition = .off
    try await wait("the next item") { queue.currentIndex == 1 && player.currentTime > 0.2 }
    #expect(player.subtitleTracks.isEmpty)
  }

  /// The small window compares its range with the clock of the layer.
  @Test func theTimelineMovesWithTheClock() async throws {
    let url = try await film("a.mp4")
    let queue = queue([url, url])
    #expect(try await queue.next())
    #expect(player.clockOffset == 0)
    try await wait("the next item") { queue.currentIndex == 1 }
    #expect(abs(player.clockOffset - Self.length) < 0.1)
    let layer = try #require(player.surface?.layer as? AVSampleBufferDisplayLayer)
    let time = layer.sampleBufferRenderer.timebase.time.seconds
    #expect(abs(time - player.clockOffset - player.currentTime) < 0.1)
  }
}
