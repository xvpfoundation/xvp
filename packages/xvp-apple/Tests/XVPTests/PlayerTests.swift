import AVFoundation
import Observation
import SwiftUI
import Testing

@testable import XVP

@Suite(.serialized) @MainActor
struct PlayerTests {
  init() async throws { try await SimulatorAudio.prepare() }

  private var clip: URL {
    get throws { try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4")) }
  }

  @Test func initialStateAndValidation() async throws {
    let player = XVPPlayer()
    #expect(player.state == .idle)
    #expect(!player.canStepForward)
    #expect(!player.canStepBackward)
    await #expect(throws: XVPError.seekUnavailable) { try await player.stepBackward() }
    #expect(!player.wantsPlayback)
    #expect(!player.setRate(.nan))
    #expect(player.setRate(0.25))
    #expect(!player.setRate(0.24))
    #expect(player.preferredRate == 0.25)
    #expect(player.setRate(3))
    #expect(!player.setRate(3.01))
    #expect(player.preferredRate == 3)
    #expect(player.setRate(1.5))
    let invalid = try #require(URL(string: "https://user:secret@example.invalid/movie.mp4"))
    await #expect(throws: XVPError.invalidSource) { try await player.open(invalid) }
    await #expect(throws: XVPError.seekUnavailable) { try await player.seek(to: .nan) }
    player.close()
    player.close()
  }

  @Test func invalidPortPreservesPausedMedia() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(clip, decoding: .software)
    try await player.seek(to: 1.25)
    let original = try #require(player.software)
    for port in ["0", "65536", "", "9999999999999999999999999"] {
      let invalid = try #require(URL(string: "http://127.0.0.1:\(port)/video.mp4"))
      await #expect(throws: XVPError.invalidSource) { try await player.open(invalid) }
    }
    let primary = try labURL("/live.ts")
    let backup = try #require(URL(string: "http://127.0.0.1:65536/live.ts"))
    await #expect(throws: XVPError.invalidSource) {
      try await player.openLive(primary, alternatives: [backup])
    }
    #expect(player.software === original)
    #expect(player.state == .paused)
    #expect(abs(player.currentTime - 1.25) < 0.1)
  }

  @Test func forcedAspectFitsBothOrientations() throws {
    let aspect = try #require(XVPVideoSizing.fourByThree.forcedAspect)
    #expect(
      VideoLayout.fitted(aspect, in: .init(width: 1920, height: 1080), fallback: .zero)
        == CGSize(width: 1440, height: 1080))
    #expect(
      VideoLayout.fitted(aspect, in: .init(width: 320, height: 640), fallback: .zero)
        == CGSize(width: 320, height: 240))
    #expect(
      VideoLayout.fitted(aspect, in: .init(width: nil, height: 240), fallback: .zero)
        == CGSize(width: 320, height: 240))
    #expect(XVPVideoSizing.sixteenByNine.gravity == .resize)
  }

  @Test(arguments: [false, true])
  func displayLayerOwnershipSurvivesEitherTeardownOrder(_ returnToInline: Bool) {
    let inline = CALayer()
    inline.bounds = CGRect(x: 0, y: 0, width: 320, height: 180)
    let expanded = CALayer()
    expanded.bounds = CGRect(x: 0, y: 0, width: 640, height: 360)
    var first = SampleView.Attachment()
    var second = SampleView.Attachment()
    let picture = AVSampleBufferDisplayLayer()
    first.attach(picture, to: inline)
    first.layout(in: inline)
    #expect(picture.frame == inline.bounds)
    second.attach(picture, to: expanded)
    second.layout(in: expanded)
    first.attach(picture, to: inline)
    first.layout(in: inline)
    #expect(picture.superlayer === expanded)
    #expect(picture.frame == expanded.bounds)

    if returnToInline {
      second.attach(nil, to: expanded)
      #expect(picture.superlayer == nil)
      first.attach(picture, to: inline)
      first.layout(in: inline)
      #expect(picture.superlayer === inline)
      #expect(picture.frame == inline.bounds)
      first.attach(nil, to: inline)
    } else {
      first.attach(nil, to: inline)
      #expect(picture.superlayer === expanded)
      second.attach(nil, to: expanded)
    }
    #expect(picture.superlayer == nil)
  }

  @Test func preferredAndRunningRates() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    #expect(player.setRate(1.5))
    for path in [XVPPlayer.Decoding.native, .software] {
      try await player.open(clip, decoding: path)
      #expect(player.preferredRate == 1.5)
      #expect(player.playbackRate == 0)
      player.play()
      try await eventually { player.playbackRate == 1.5 }
      player.pause()
      try await eventually { player.playbackRate == 0 }
      #expect(player.preferredRate == 1.5)
    }
  }

  @Test func videoSizingAndStatistics() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    #expect(await player.statistics() == nil)
    #expect(player.videoSizing == .fit)
    player.videoSizing = .fill
    try await player.open(clip, decoding: .software)
    #expect(player.software?.layer.videoGravity == .resizeAspectFill)
    player.videoSizing = .stretch
    #expect(player.software?.layer.videoGravity == .resize)
    let sample = await player.statistics()
    #expect(sample?.output == .sampleBuffers)
    #expect(sample?.bytesTransferred == nil)
    try await player.open(clip, decoding: .native)
    #expect(player.videoSizing == .stretch)
    let native = await player.statistics()
    #expect(native?.output == .native)
    #expect(native?.videoFrames == nil)
    player.close()
    #expect(await player.statistics() == nil)
  }

  @Test func pictureAdjustmentsReachDecodedPixels() async throws {
    #expect(XVPPicture(contrast: 201) == nil)
    #expect(XVPPicture(brightness: -101) == nil)
    #expect(XVPPicture(saturation: -1) == nil)
    var options = XVPOptions()
    options.picture = XVPPicture()
    #expect(!options.requiresReader)
    // Hardware decoding is a preference on the Rust path, not a reason to
    // leave the system player.
    #expect(options.hardware)
    let player = XVPPlayer()
    defer { player.close() }
    for brightness in [-100, 100] {
      options.picture = XVPPicture(brightness: brightness, saturation: 0)
      let image = try await XVPMedia.thumbnail(clip, at: 1, maximumSize: 64, options: options)
      let context = try #require(
        CGContext(
          data: nil, width: 1, height: 1, bitsPerComponent: 8,
          bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      context.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
      let rgb = try #require(context.data).assumingMemoryBound(to: UInt8.self)
      for channel in 0..<3 {
        #expect(brightness > 0 ? rgb[channel] > 245 : rgb[channel] < 10)
      }
    }
    try await player.open(clip, options: options)
    try await eventually { player.progress.videoFrames > 0 }
    // An adjustment or a subtitle is drawn on a copy of the picture, so the
    // hardware decoder stays in use. The simulator has no hardware decoder
    // and plays the same source in software.
    #if !targetEnvironment(simulator)
      #expect(player.progress.usesVideoToolbox)
    #endif
    #expect(player.progress.compositedFrames == 0)
    try await player.setSubtitles(Data("1\n00:00:00,000 --> 00:00:03,000\nTest".utf8))
    try await eventually { player.progress.compositedFrames > 0 }
    #if !targetEnvironment(simulator)
      #expect(player.progress.usesVideoToolbox)
    #endif
    options.hardware = false
    try await player.open(clip, options: options)
    try await eventually { player.progress.videoFrames > 0 }
    #expect(!player.progress.usesVideoToolbox)
  }

  @Test func capturePausedPictures() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    #expect(await player.snapshot() == nil)
    for path in [XVPPlayer.Decoding.native, .software] {
      try await player.open(clip, decoding: path)
      let surface = CALayer()
      if let layer = player.software?.layer {
        surface.addSublayer(layer)
        layer.frame = CGRect(x: 0, y: 0, width: 160, height: 90)
        try await eventually { player.progress.displayReady }
      }
      defer { player.software?.layer.removeFromSuperlayer() }
      #expect(await player.snapshot(maximumSize: 0) == nil)
      let image = await player.snapshot(maximumSize: 64)
      #expect(image?.width == 64, "Capture path \(path)")
      #expect(player.state == .paused)
      player.play()
      #expect(await player.snapshot() == nil)
      #expect(player.wantsPlayback)
    }
  }

  @Test func equalizerChangesStayOnTheSameWorker() async throws {
    #expect(XVPEqualizer(gains: [1, 2]) == nil)
    #expect(XVPEqualizer(gains: Array(repeating: -13, count: 10)) == nil)
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    #expect(!player.setEqualizer(.dialogue))
    var options = XVPOptions()
    options.equalizer = .bass
    try await player.open(clip, autoplay: true, options: options)
    let worker = try #require(player.software?.worker)
    try await eventually { player.currentTime > 0.1 }
    #expect(player.setEqualizer(.dialogue))
    #expect(player.options.equalizer == .dialogue)
    try await eventually { player.currentTime > 0.8 }
    #expect(player.setEqualizer(nil))
    #expect(player.software?.worker == worker)
    #expect(player.options.equalizer == nil)
    try await player.open(clip, decoding: .native)
    #expect(!player.setEqualizer(.bass))
  }

  @Test func positionedTextFollowsSeeksAndDelay() async throws {
    let vtt = Data(
      """
      WEBVTT

      00:00.000 --> 00:01.000 line:15% position:75% align:end
      Top right

      00:00.000 --> 00:02.500
      Default
      """.utf8)
    let player = XVPPlayer()
    defer { player.close() }
    for path in [XVPPlayer.Decoding.native, .software] {
      try await player.open(clip, decoding: path)
      try await player.setSubtitles(vtt)
      let placement = try #require(player.activeCues.first?.placement)
      #expect(placement.x == 0.75 && placement.y == 0.15)
      #expect(placement.anchorX == 1 && placement.anchorY == 0)
      #expect(player.caption == "Top right\nDefault")
      if player.usesSoftwareDecoding {
        try await eventually { player.progress.compositedFrames > 0 }
      }
      try await player.seek(to: 1.5)
      try await eventually { player.activeCues.count == 1 }
      #expect(player.activeCues.first?.placement == nil)
      player.subtitleDelay = 1
      #expect(player.activeCues.count == 2)
      player.close()
      player.subtitleDelay = 0
      #expect(player.activeCues.isEmpty)
    }
  }

  @Test func onlyTheLatestExternalSubtitleRequestCanPublish() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(clip, decoding: .native)
    let first = Data("WEBVTT\n\n00:00.000 --> 00:03.000\nFirst".utf8)
    let second = Data("WEBVTT\n\n00:00.000 --> 00:03.000\nSecond".utf8)
    try await player.setSubtitles(first)
    #expect(player.caption == "First")

    for replacement: Data? in [nil, second] {
      // Queue the newer request on this actor before the older one yields
      // to the concurrent parser. No particular parse duration is required.
      let next = Task { try await player.setSubtitles(replacement) }
      do {
        try await player.setSubtitles(first)
        Issue.record("A superseded subtitle request completed")
      } catch is CancellationError {}
      try await next.value
      #expect(player.caption == (replacement == nil ? nil : "Second"))
    }

    let cancelled = Task { try await player.setSubtitles(nil) }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    #expect(player.caption == "Second")
  }

  @Test func audioTiming() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(clip, decoding: .native)
    await #expect(throws: XVPError.audioDelayUnavailable) { try await player.setAudioDelay(0.1) }
    var options = XVPOptions()
    options.audioDelay = 0.125
    try await player.open(clip, options: options)
    try #require(player.usesSoftwareDecoding)
    for delay in [0.125, -0.1, 0] {
      try await player.setAudioDelay(delay)
      try await player.seek(to: 1.5)
      try await eventually { player.progress.audioPresentationTime != nil }
      let raw = try #require(player.progress.audioTimestamp)
      let presentation = try #require(player.progress.audioPresentationTime)
      #expect(abs(presentation - raw - delay) < 0.0001)
      #expect(player.state == .paused)
    }
    for invalid in [Double.nan, .infinity, -0.201] {
      await #expect(throws: XVPError.audioDelayUnavailable) {
        try await player.setAudioDelay(invalid)
      }
    }
    #expect(player.options.audioDelay == 0)
    player.play()
    try await eventually { player.state == .playing }
    try await player.setAudioDelay(-0.05)
    try await eventually { player.state == .playing && player.currentTime > 2 }
    player.close()
    #expect(player.options.audioDelay == 0)
  }

  @Test func reachLastVariablePictureByTime() async throws {
    let url = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    for path in [XVPPlayer.Decoding.software, .native] {
      try await player.open(url, decoding: path)
      let duration = try #require(player.duration)
      #expect(abs(duration - 0.96) < 0.001)
      try await player.seek(to: 0.92)
      #expect(abs(player.currentTime - 0.92) < 0.001)
      #expect(player.state == .paused)
      if path == .software {
        let pts = try #require(player.progress.firstVideoTime)
        #expect(abs(pts - 0.92) < 0.001)
        // The picture at 680 ms lasts until 920 ms in presentation
        // order, though its decode-table duration is only 80 ms.
        try await player.seek(to: 0.8)
        let previous = try #require(player.progress.firstVideoTime)
        #expect(abs(previous - 0.68) < 0.001)
        #expect(abs(player.currentTime - 0.8) < 0.001)
        let next = try #require(try await player.stepForward())
        #expect(abs(next - 0.92) < 0.001)
      }
    }
  }

  @Test func stepVariableRateVideo() async throws {
    let url = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    for path in [XVPPlayer.Decoding.software, .native] {
      try await player.open(url, decoding: path)
      #expect(player.canStepForward)
      for expected in [0.04, 0.16, 0.24, 0.40, 0.44, 0.68, 0.92] {
        let next = try await player.stepForward()
        let time = try #require(next)
        #expect(abs(time - expected) < 0.001)
        #expect(player.state == .paused)
      }
      #expect(try await player.stepForward() == nil)
    }
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func stepBackwardVariable(_ path: XVPPlayer.Decoding) async throws {
    let url = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(url, decoding: path)
    try #require(player.canStepBackward)
    #expect(try await player.stepBackward() == nil)
    try await player.seek(to: 0.92)
    for expected in [0.68, 0.44, 0.40, 0.24, 0.16, 0.04, 0.0] {
      let actual = try #require(try await player.stepBackward())
      try #require(abs(actual - expected) < 0.001)
      #expect(player.state == .paused && !player.wantsPlayback)
      if path == .software {
        let frame = try #require(player.progress.firstVideoTime)
        #expect(abs(frame - expected) < 0.001)
      }
    }
    #expect(try await player.stepBackward() == nil)
    try await player.seek(to: 0.80)
    let previous = try #require(try await player.stepBackward())
    #expect(abs(previous - 0.44) < 0.001)
    let next = try #require(try await player.stepForward())
    #expect(abs(next - 0.68) < 0.001)
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func backwardStepWithAudio(_ path: XVPPlayer.Decoding) async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(clip, decoding: path)
    try await player.seek(to: 1.5)
    try await player.stepForward()
    let back = try #require(try await player.stepBackward())
    #expect(abs(back - 1.5) < 0.001)
    let more = try #require(try await player.stepBackward())
    #expect(abs(more - 35.0 / 24) < 0.001)
    let cancelled = Task { @MainActor in try await player.stepBackward() }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    #expect(player.currentTime == more)
    player.play()
    try await eventually { player.currentTime > 1.7 }
    try await player.stepBackward()
    #expect(player.state == .paused && !player.wantsPlayback)
    player.close()
    #expect(!player.canStepBackward)
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func supersededBackwardStep(_ path: XVPPlayer.Decoding) async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    for replace in [false, true] {
      try await player.open(clip, decoding: path)
      try await player.seek(to: 1.5)
      try await player.stepForward()
      let (started, signal) = AsyncStream<Void>.makeStream()
      let pending = Task { @MainActor in
        signal.finish()
        try await player.stepBackward()
      }
      // Re-enter the main actor while the cursor or the reader is suspended.
      for await _ in started {}
      if replace {
        let variable = try #require(
          Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
        try await player.open(variable, decoding: path)
      } else {
        try await player.seek(to: 2)
      }
      await #expect(throws: CancellationError.self) { try await pending.value }
      #expect(abs(player.currentTime - (replace ? 0 : 2)) < 0.001)
      #expect(player.state == .paused && player.requestedPosition == nil)
    }
  }

  @Test func steppingWithAudioAcrossMultipleRendererQueues() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    var options = XVPOptions()
    options.audioDelay = 0.2
    try await player.open(clip, options: options)
    for frame in 1...60 {
      let next = try await player.stepForward()
      let time = try #require(next)
      try #require(abs(time - Double(frame) / 24) < 0.001)
    }
    #expect(player.state == .paused)
    player.play()
    try await eventually { player.currentTime > 3 }
    let raw = try #require(player.progress.audioTimestamp)
    let corrected = try #require(player.progress.audioPresentationTime)
    #expect(abs(corrected - raw - 0.2) < 0.0001)
  }

  @Test func stepWithSoundAndSeek() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    for path in [XVPPlayer.Decoding.software, .native] {
      try await player.open(clip, autoplay: true, decoding: path)
      try await eventually { player.currentTime > 0.1 }
      try await player.stepForward()
      #expect(!player.wantsPlayback)
      try await player.seek(to: 1.5)
      let next = try await player.stepForward()
      let time = try #require(next)
      #expect(abs(time - 37.0 / 24) < 0.002)
      try await Task.sleep(for: .milliseconds(150))
      #expect(abs(player.currentTime - time) < 0.002)
      let second = try await player.stepForward()
      let following = try #require(second)
      #expect(abs(following - 38.0 / 24) < 0.002)
      player.play()
      try await eventually { player.currentTime > 1.8 }
    }
  }

  @Test func navigationPreservesPauseAndRejectsInvalidInput() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    for path in [XVPPlayer.Decoding.native, .software] {
      try await player.open(clip, decoding: path)
      try await player.seek(toFraction: 0.5)
      #expect(abs(player.currentTime - 2) < 0.1)
      try await player.skip(0.5)
      #expect(abs(player.currentTime - 2.5) < 0.1)
      let before = player.currentTime
      await #expect(throws: XVPError.seekUnavailable) { try await player.seek(toFraction: 1.1) }
      await #expect(throws: XVPError.seekUnavailable) { try await player.skip(.infinity) }
      await #expect(throws: XVPError.seekUnavailable) { try await player.seek(toChapter: -1) }
      #expect(player.currentTime == before)
      try await player.skip(-30)
      #expect(player.currentTime < 0.1)
      #expect(player.state == .paused)
    }
  }

  @Test func nativeTrackSelectionDoesNotSupersedeASeek() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(clip, decoding: .native)
    try await eventually { player.media != nil }

    // Both tasks run on the main actor, one after the other. So the second one begins as soon
    // as the seek waits for AVPlayer, and before the seek can hear that it is done.
    let seek = Task { try await player.seek(to: 2.25) }
    let selection = Task {
      #expect(player.requestedPosition == 2.25)
      // The sample has no subtitle group. Even an unsuccessful selection
      // must leave the pending seek able to clear its target.
      try? await player.select(.subtitle, id: nil)
    }
    await selection.value
    try await seek.value
    #expect(player.requestedPosition == nil)
    #expect(abs(player.currentTime - 2.25) < 0.1)
  }

  @Test func repeatSectionsOnBothOutputs() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    for path in [XVPPlayer.Decoding.native, .software] {
      try await player.open(clip, decoding: path)
      try await player.repeatSection(0.5..<1.1)
      #expect(player.state == .paused)
      await #expect(throws: XVPError.seekUnavailable) { try await player.repeatSection(2..<6) }
      #expect(player.loopRange == 0.5..<1.1)
      let events = player.events()
      var wraps = 0
      var finishes = 0
      let observer = Task {
        for await event in events {
          if case .seeked(let target, _) = event.kind, target == 0.5 { wraps += 1 }
          if case .finished = event.kind { finishes += 1 }
        }
      }
      defer { observer.cancel() }
      player.setRate(2)
      player.play()
      try await eventually { wraps >= 2 || player.state == .ended }
      #expect(wraps >= 2)
      #expect(finishes == 0)
      #expect(player.wantsPlayback)
      player.clearLoop()
      try await eventually { player.currentTime > 1.3 }
      player.pause()
      try await player.repeatSection(1..<2)
      try await player.skip(2)
      #expect(player.loopRange == nil)
      try await player.repeatSection(1..<2)
      player.close()
      #expect(player.loopRange == nil)
    }
  }

  @Test(arguments: [false, true])
  func shuffledQueueRestoresOnlyAuthorizedItems(useReader: Bool) async throws {
    struct Generator: RandomNumberGenerator {
      var state: UInt64 = 17
      mutating func next() -> UInt64 {
        state = state &* 6_364_136_223_846_793_005 &+ 1
        return state
      }
    }
    let url = try clip
    var options = XVPOptions()
    if useReader { options.mode = .finite }
    var secret = options
    secret.headers = ["Authorization": "private-token"]
    let signed = try #require(URL(string: "https://example.invalid/a?ticket=private-link"))
    let hidden = XVPQueue.Item(signed, title: "private-name", options: secret)
    let entries =
      (0..<8).map { XVPQueue.Item(url, title: String($0), options: options) }
      + [hidden, hidden]
    let queue = XVPQueue(entries)
    defer { queue.removeAll() }
    queue.repeatMode = .all
    queue.player.isMuted = true
    try await queue.play(at: 1)
    queue.player.pause()
    let item = queue.player.output.currentItem
    let worker = queue.player.software?.worker
    #expect((worker != nil) == useReader)
    var rng = Generator()
    queue.shuffle(using: &rng)
    #expect(queue.index == 1)
    #expect(queue.player.output.currentItem === item)
    #expect(queue.player.software?.worker == worker)
    #expect(queue.player.state == .paused)
    #expect(queue.items.prefix(2).map(\.id) == entries.prefix(2).map(\.id))
    #expect(queue.items.map(\.id) != entries.map(\.id))
    #expect(queue.items.map(\.id).sorted() == entries.map(\.id).sorted())
    var ids: [UUID: UUID] = [:]
    var library: [UUID: XVPQueue.Item] = [:]
    for entry in entries where ids[entry.id] == nil {
      let key = UUID()
      ids[entry.id] = key
      library[key] = .init(url, title: entry.title, options: options)
    }
    #expect(throws: XVPError.invalidSource) { try queue.archive(libraryIDs: [:]) }
    let data = try queue.archive(libraryIDs: ids)
    let message = String(decoding: data, as: UTF8.self)
    for field in ["private-", "Authorization", "example.invalid", "Clip", url.absoluteString] {
      #expect(!message.contains(field))
    }
    #expect(throws: XVPError.invalidSource) { try XVPQueue.restore(data, library: [:]) }
    #expect(queue.index == 1)
    let expected = queue.items.map(\.title)
    try await queue.player.shutdown()
    let (fresh, selected) = try XVPQueue.restore(data, library: library)
    defer { fresh.removeAll() }
    #expect(fresh.player.state == .idle)
    #expect(fresh.index == nil)
    #expect(fresh.repeatMode == .all)
    #expect(fresh.items.map(\.title) == expected)
    #expect(fresh.items.allSatisfy { $0.options.headers.isEmpty && $0.url == url })
    #expect(Set(fresh.items.map(\.id)).count == entries.count)
    fresh.player.isMuted = true
    let start = try #require(selected)
    #expect(start == 1)
    let cancelled = Task { try await fresh.play(at: start) }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    #expect(fresh.index == nil)
    try await fresh.play(at: start)
    #expect(fresh.player.usesSoftwareDecoding == useReader)
    try await eventually { fresh.player.currentTime > 0.1 }
    try await fresh.previous()
    #expect(fresh.index == 0)
    try await fresh.previous()
    #expect(fresh.index == entries.count - 1)
    fresh.shuffle()
    #expect(fresh.items.map(\.title) == expected)
    try await fresh.next()
    #expect(fresh.index == 0)
    try await fresh.player.shutdown()
  }

  @Test func queueArchiveLimits() throws {
    let queue = XVPQueue()
    queue.shuffle()
    let empty = try queue.archive(libraryIDs: [:])
    let restored = try XVPQueue.restore(empty, library: [:])
    #expect(restored.selectedIndex == nil)
    #expect(restored.queue.items.isEmpty)
    let entry = try XVPQueue.Item(clip)
    let key = UUID()
    let ids = [entry.id: key]
    let library = [key: entry]
    let full = XVPQueue(Array(repeating: entry, count: 4096))
    full.repeatMode = .one
    let data = try full.archive(libraryIDs: ids)
    let (copy, _) = try XVPQueue.restore(data, library: library)
    #expect(copy.items.count == 4096)
    #expect(copy.repeatMode == .one)
    full.append(entry)
    #expect(throws: XVPError.invalidSource) { try full.archive(libraryIDs: ids) }
    let oversized = try JSONSerialization.data(withJSONObject: [
      "version": 1, "mode": "off", "order": Array(repeating: key.uuidString, count: 4097),
    ])
    #expect(oversized.count < 192 * 1024)
    for malformed in [
      Data(), Data(repeating: 32, count: 192 * 1024 + 1), oversized,
      Data(#"{"version":2,"order":[],"mode":"off"}"#.utf8),
      Data(#"{"version":1,"order":[],"mode":"all","selected":0}"#.utf8),
      Data(#"{"version":1,"order":[],"mode":"one","selected":-1}"#.utf8),
      Data(#"{"version":1,"order":[],"mode":"bogus"}"#.utf8),
    ] {
      #expect(throws: XVPError.invalidSource) { try XVPQueue.restore(malformed, library: library) }
    }
  }

  @Test func rejectedQueueReplacementKeepsTheActiveEntry() async throws {
    let invalid = try #require(URL(string: "https://user:secret@example.invalid/movie.mp4"))
    var options = XVPOptions()
    options.audioDelay = 1
    let queue = try XVPQueue([
      .init(clip), .init(invalid), .init(clip, options: options), .init(clip),
    ])
    defer { queue.removeAll() }
    queue.player.isMuted = true
    await #expect(throws: XVPError.invalidSource) { try await queue.play(at: 1) }
    #expect(queue.index == nil)
    try await queue.play(at: 0)
    let active = try #require(queue.player.output.currentItem)
    await #expect(throws: XVPError.invalidSource) { try await queue.next() }
    #expect(queue.index == 0)
    await #expect(throws: XVPError.audioDelayUnavailable) { try await queue.play(at: 2) }
    #expect(queue.index == 0)

    let cancelled = Task { try await queue.play(at: 3) }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    #expect(queue.index == 0)
    try queue.remove(at: 1)
    #expect(queue.player.output.currentItem === active)
    #expect(queue.player.wantsPlayback)
  }

  @Test(arguments: [false, true])
  func loopAtEOFDoesNotAdvanceTheQueue(useReader: Bool) async throws {
    var options = XVPOptions()
    if useReader { options.mode = .finite }
    let queue = try XVPQueue([.init(clip, options: options), .init(clip)])
    defer { queue.removeAll() }
    let player = queue.player
    player.isMuted = true
    try await queue.play(at: 0)
    #expect(player.usesSoftwareDecoding == useReader)
    let end = try #require(player.duration)
    try await player.repeatSection((end - 0.8)..<end)
    try await eventually { player.currentTime > end - 0.35 }
    try await eventually { player.currentTime < end - 0.4 }
    #expect(queue.index == 0)
    #expect(player.wantsPlayback)
    player.clearLoop()
    try await eventually { queue.index == 1 }
    #expect(player.loopRange == nil)
  }

  @Test(arguments: [false, true])
  func clearingNativeLoopDuringReturnPreservesIntent(pause: Bool) async throws {
    let queue = try XVPQueue([.init(clip), .init(clip)])
    defer { queue.removeAll() }
    let player = queue.player
    player.isMuted = true
    try await queue.play(at: 0)
    let item = try #require(player.output.currentItem)
    let end = try #require(player.duration)
    try await player.repeatSection((end - 0.8)..<end)
    // Queue the user action as soon as the return seek starts, without
    // polling for a brief in-flight state or relying on a particular rate.
    withObservationTracking {
      _ = player.requestedPosition
    } onChange: {
      Task { @MainActor in
        player.clearLoop()
        if pause { player.pause() }
      }
    }
    try await eventually { player.loopRange == nil && player.requestedPosition == nil }
    try #require(queue.index == 0)
    #expect(player.wantsPlayback == !pause)
    if pause {
      #expect(player.state == .paused)
      #expect(player.output.rate == 0)
      player.play()
    }
    // A delayed notification from the wrapped end must not consume this
    // pass. Only the next real crossing of the end advances the queue.
    try await player.seek(to: end - 0.7)
    NotificationCenter.default.post(name: AVPlayerItem.didPlayToEndTimeNotification, object: item)
    try await eventually { player.currentTime > end - 0.35 || queue.index != 0 }
    try #require(queue.index == 0)
    try await eventually { queue.index == 1 }
  }

  @Test func playPauseSeekReplayAndRelease() async throws {
    var owner: XVPPlayer? = XVPPlayer()
    weak var released: XVPPlayer?
    released = owner
    try await exercise(try #require(owner))
    owner = nil
    #expect(released == nil)
  }

  private func exercise(_ player: XVPPlayer) async throws {
    player.isMuted = true
    try await player.open(clip)
    #expect(player.state == .paused)
    #expect(player.output.isMuted)
    #expect(!player.isLive)
    let duration = try #require(player.duration)
    #expect(abs(duration - 4) < 0.15)
    player.play()
    try await eventually { player.state == .playing && player.currentTime > 0.1 }
    player.pause()
    #expect(player.state == .paused)
    try await player.seek(to: 2.25)
    #expect(abs(player.currentTime - 2.25) < 0.1)
    player.setRate(2)
    player.play()
    try await eventually { player.state == .ended }
    player.play()
    try await eventually { player.state == .playing && player.currentTime < 2 }
    player.close()
    #expect(player.output.currentItem == nil)
    #expect(player.state == .idle)
  }

  // Wait until open has suspended on the main actor before superseding it.
  private func beginOpening(
    _ player: XVPPlayer, autoplay: Bool = true, decoding: XVPPlayer.Decoding = .automatic
  ) async -> Task<Void, Error> {
    let (started, signal) = AsyncStream<Void>.makeStream()
    let pending = Task {
      signal.finish()
      try await player.open(clip, autoplay: autoplay, decoding: decoding)
    }
    for await _ in started {}
    #expect(player.state == .loading)
    return pending
  }

  @Test func playbackRequestsDuringOpenOverrideAutoplay() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    for path in [XVPPlayer.Decoding.native, .software] {
      let autoplay = await beginOpening(player, decoding: path)
      #expect(player.wantsPlayback)
      player.pause()
      #expect(!player.wantsPlayback)
      try await autoplay.value
      #expect(player.state == .paused)
      #expect(!player.wantsPlayback)
      #expect(player.playbackRate == 0)

      let paused = await beginOpening(player, autoplay: false, decoding: path)
      #expect(!player.wantsPlayback)
      player.play()
      #expect(player.wantsPlayback)
      try await paused.value
      try await eventually { player.state == .playing }
    }
  }

  @Test func interruptionDuringOpenRespectsAnExplicitPause() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    let pending = await beginOpening(player)
    player.interruption(began: true, resume: false)
    try await pending.value
    #expect(player.state == .paused)
    player.interruption(began: false, resume: true)
    try await eventually { player.state == .playing }

    let replacement = await beginOpening(player)
    player.interruption(began: true, resume: false)
    player.pause()
    player.interruption(began: false, resume: true)
    try await replacement.value
    #expect(player.state == .paused)
    #expect(!player.wantsPlayback)
  }

  @Test func retiredNativeSeekCannotPinTheReplacementPlayhead() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    for recoverable in [true, false] {
      try await player.open(clip, decoding: .native)
      let item = try #require(player.output.currentItem)
      let operation = Task {
        // The notification enqueues its handler on the main actor. Start
        // seeking before yielding so the handler retires an outstanding seek.
        let error = NSError(domain: recoverable ? NSURLErrorDomain : "XVPTests", code: -1005)
        NotificationCenter.default.post(
          name: AVPlayerItem.failedToPlayToEndTimeNotification, object: item,
          userInfo: [AVPlayerItemFailedToPlayToEndTimeErrorKey: error])
        try await player.seek(to: 2)
      }
      await #expect(throws: CancellationError.self) { try await operation.value }
      #expect(player.requestedPosition == nil)
      #expect(player.output.currentItem == nil)
      if recoverable {
        #expect(player.state == .paused)
        player.play()
        #expect(player.currentTime == 2)
        try await eventually { player.state == .playing && player.requestedPosition == nil }
        #expect(player.output.currentTime().seconds > 1.95)
        try await eventually { player.currentTime > 2.25 }
        #expect(player.reconnectAttempts == 1)
        player.pause()
        let origin = player.output.currentTime().seconds
        try await player.skip(0.1)
        #expect(abs(player.currentTime - (origin + 0.1)) < 0.1)
      } else {
        // Media that the system player refused. Rust loads it again on play.
        #expect(player.state == .paused && player.error == nil)
      }
    }
  }

  @Test func frozenLocalNativeClockFallsBack() async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(clip)
    try #require(!player.usesSoftwareDecoding)
    // Hold the native clock at the beginning without pausing XVP. A scheduled
    // start beyond the test deadline cannot advance the item on its own.
    let host = CMClockGetTime(CMClockGetHostTimeClock())
    player.output.automaticallyWaitsToMinimizeStalling = false
    player.play()
    player.output.setRate(1, time: .zero, atHostTime: host + CMTime(value: 30, timescale: 1))
    try await eventually { player.usesSoftwareDecoding && player.currentTime > 0.1 }
    #expect(player.reconnectAttempts == 0)
    #expect(player.isMuted)
    #expect(player.state == .playing)
  }

  @Test func nativeControlsAndReplacement() async throws {
    let player = XVPPlayer()
    player.isMuted = true
    let first = await beginOpening(player)
    try await player.open(clip)
    await #expect(throws: CancellationError.self) { try await first.value }
    player.output.play()
    try await eventually { player.state == .playing }
    player.output.pause()
    try await eventually { player.state == .paused }
    player.close()
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func redactedPlaybackReport(path: XVPPlayer.Decoding) async throws {
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    #expect(player.playbackReport() == nil)
    var options = XVPOptions()
    if path == .software { options.headers = ["Authorization": "never-export-this"] }
    try await player.open(clip, decoding: path, options: options)
    try await player.setSubtitles(Data("WEBVTT\n\n00:00.000 --> 00:03.000\nPrivate caption".utf8))
    player.play()
    try await eventually { player.state == .playing && player.currentTime > 0.1 }
    player.pause()
    let snapshot = try #require(player.playbackReport())
    await #expect(throws: XVPError.seekUnavailable) { try await player.seek(to: .nan) }
    try await player.seek(to: 0.75)
    let text = try #require(player.playbackReport())
    #expect(!snapshot.contains("\"seek\""))
    for value in ["Clip", "file:", "Private caption", "never-export-this", "Authorization"] {
      #expect(!text.contains(value))
    }
    let report = try #require(
      try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any])
    #expect(
      Set(report.keys)
        == Set([
          "version", "readyMs", "startupMs", "seeks", "stalls", "stalledMs", "discarded", "events",
        ]))
    #expect(report["version"] as? Int == 1)
    #expect(report["seeks"] as? Int == 1)
    #expect(report["stalls"] as? Int == 0)
    #expect(report["discarded"] as? Int == 0)
    #expect(report["readyMs"] is Int)
    #expect(report["startupMs"] is Int)
    let trace = try #require(report["events"] as? [[Any]])
    let times = trace.compactMap { $0.first as? Int }
    let kinds = trace.compactMap { $0.last as? String }
    #expect(trace.allSatisfy { $0.count == 2 })
    #expect(times.count == trace.count && times.sorted() == times)
    #expect(kinds.first == "open" && kinds.last == "seek")
    #expect(kinds.contains("ready") && kinds.contains("play") && kinds.contains("playing"))
    #expect(kinds.lastIndex(of: "paused") ?? 0 > kinds.firstIndex(of: "playing") ?? 0)
    try await player.open(clip, decoding: path)
    let next = try #require(player.playbackReport())
    #expect(!next.contains("\"seek\"") && !next.contains("\"playing\""))
    try await player.shutdown()
    #expect(player.playbackReport() == nil)
  }

  @Test func reportRetainsCountsAcrossTraceEviction() throws {
    let session = Session()
    session.record(.ready)
    session.record(.play)
    session.record(.playing)
    session.record(.buffering)
    session.record(.reconnecting)
    session.record(.playing)
    for _ in 0..<1024 { session.record(.seek) }
    let data = Data(try #require(session.report()).utf8)
    let values = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
    let events = try #require(values["events"] as? [[Any]])
    #expect(events.count == 128)
    #expect(events.allSatisfy { $0.last as? String == "seek" })
    #expect(values["discarded"] as? Int == 903)
    #expect(values["seeks"] as? Int == 1024)
    #expect(values["stalls"] as? Int == 1)
  }

  @Test func cancellationAndRecoveryAfterFailure() async throws {
    let player = XVPPlayer()
    let pending = await beginOpening(player)
    pending.cancel()
    await #expect(throws: CancellationError.self) { try await pending.value }
    #expect(player.state == .idle)
    #expect(player.playbackReport() == nil)
    let missing = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    await #expect(throws: XVPError.self) { try await player.open(missing) }
    #expect(player.state == .failed)
    let failure = try #require(player.playbackReport())
    #expect(failure.contains("\"error\""))
    #expect(!failure.contains(missing.lastPathComponent))
    #if DEBUG && os(macOS)
      let failed = try ExportCheck(player)
      #expect(failed.events.last?.1 == "error" && failed.stalls == 0)
    #endif
    try await player.open(clip)
    #expect(player.error == nil)
    #expect(player.state == .paused)
  }

  @Test func rejectedHLSWithPlaylistSuffixDoesNotCycleBetweenReaders() async throws {
    let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".m3u")
    defer { try? FileManager.default.removeItem(at: url) }
    // Rust recognizes HLS despite the extension. There are no playable segments.
    try "#EXTM3U\n#EXT-X-TARGETDURATION:invalid\n#EXT-X-ENDLIST\n".write(
      to: url, atomically: true, encoding: .utf8)
    let player = XVPPlayer()
    defer { player.close() }
    let events = player.events()
    let observer = Task {
      for await event in events {
        if event.kind == .fallback {
          // A regression would otherwise rearm the open timeout on every hop.
          Issue.record("A rejected HLS manifest was sent back to the reader")
          player.close()
          return
        }
        if case .finished = event.kind { return }
      }
    }
    defer { observer.cancel() }
    await confirmation("AVPlayer receives the HLS item once") { attached in
      let observation = player.output.observe(\.currentItem, options: [.new]) { _, change in
        if let item = change.newValue, item != nil { attached() }
      }
      defer { observation.invalidate() }
      await #expect(throws: XVPError.self) { try await player.open(url) }
    }
    #expect(player.state == .failed)
    #expect(player.reconnectAttempts == 0)
    #if DEBUG && os(macOS)
      let rejected = try ExportCheck(player)
      #expect(rejected.events.last?.1 == "error" && rejected.stalls == 0)
    #endif
    try await player.open(clip)
    #expect(player.state == .paused)
    #if DEBUG && os(macOS)
      let recovered = try ExportCheck(player)
      #expect(!recovered.events.contains { $0.1 == "error" })
      #expect(recovered.events.first?.1 == "open" && recovered.discarded == 0)
    #endif
  }

  #if targetEnvironment(simulator) || os(macOS) || os(tvOS)
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func systemSubtitleChangesRefreshThePausedInventory() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(labURL("/media/subtitles.m3u8"), decoding: .native)
      let item = try #require(player.output.currentItem)
      let group = try #require(try await item.asset.loadMediaSelectionGroup(for: .legible))
      try #require(group.options.count >= 2)
      try await eventually { player.media?.tracks.contains { $0.kind == .subtitle } == true }

      // Simulate the AVKit path. These commands bypass the public XVP API.
      for index in [1, 0] {
        item.select(group.options[index], in: group)
        try await eventually {
          player.media?.tracks.contains {
            $0.kind == .subtitle && $0.id == Int32(index) && $0.selected
          } == true
        }
        #expect(player.state == .paused && !player.wantsPlayback)
      }
      item.select(nil, in: group)
      try await eventually {
        player.media?.tracks.contains { $0.kind == .subtitle && $0.selected } == false
      }
      // A late event from the retired item cannot restore its inventory.
      try await player.open(clip, decoding: .native)
      let replacement = try #require(player.output.currentItem)
      let expected = try await XVPMedia.native(replacement.asset, item: replacement)
      try await eventually { player.media == expected }
      NotificationCenter.default.post(
        name: AVPlayerItem.mediaSelectionDidChangeNotification, object: item)
      await Task.yield()
      #expect(player.media == expected)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func localHLS() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let base = try labURL("/")
      try await player.open(base.appending(path: "media/low.m3u8"), autoplay: true)
      try await eventually { player.state == .playing && player.currentTime > 0.25 }
      #expect(!player.isLive)
      #expect(player.duration != nil)
      try await player.open(base.appending(path: "live.m3u8"), autoplay: true)
      try await eventually { player.state == .playing && player.currentTime > 0.25 }
      #expect(player.isLive)
      #expect(player.duration == nil)
      if let window = player.seekableRange {
        let position = (window.lowerBound + window.upperBound) / 2
        try await player.seek(to: position)
        #expect(abs(player.currentTime - position) < 0.5)
      } else {
        await #expect(throws: XVPError.seekUnavailable) { try await player.seek(to: 0) }
      }
      player.pause()
      #expect(!player.wantsPlayback)
    }
  #endif

  private func eventually(
    sourceLocation: SourceLocation = #_sourceLocation, _ condition: () -> Bool
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(7)
    while !condition() {
      try #require(ContinuousClock.now < deadline, sourceLocation: sourceLocation)
      try await Task.sleep(for: .milliseconds(40))
    }
  }
}
