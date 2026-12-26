import AVFoundation
import Testing
import os

@testable import XVP

@Suite(.serialized) @MainActor
struct CodecTests {
  init() async throws { try await SimulatorAudio.prepare() }

  @Test func localSoftwarePlayback() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: .software)
    #expect(player.usesSoftwareDecoding)
    #expect(player.state == .paused)
    player.play()
    try await wait(player) { player.currentTime > 0.25 }
    #expect((player.software?.videoFrames ?? 0) > 2)
    #expect((player.software?.audioBuffers ?? 0) > 2)
    #expect(player.software?.audio?.isMuted == true)
    player.pause()
    try await player.seek(to: 2.5)
    #expect(abs(player.currentTime - 2.5) < 0.1)
    player.setRate(2)
    player.play()
    try await wait(player) { player.state == .ended }
    player.play()
    try await wait(player) { player.currentTime > 0.1 && player.currentTime < 2 }
    try await player.open(clip)
    #expect(!player.usesSoftwareDecoding)
    #expect(player.state == .paused)
  }

  @Test func inspectSwitchAndSeekWithCaptions() async throws {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let thumbnail = try await XVPMedia.thumbnail(url, at: 1.5, maximumSize: 64)
    #expect(thumbnail.width == 64)
    let info = try await XVPMedia.inspect(url)
    #expect(info.chapters.map(\.title) == ["Opening", "Closing"])
    #expect(info.tracks.filter { $0.kind == .audio }.map(\.language) == ["eng", "fra"])
    let french = try #require(info.tracks.first { $0.language == "fra" })
    let text = try #require(info.tracks.first { $0.kind == .subtitle })
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(url)
    try await player.seek(toChapter: 1)
    #expect(abs(player.currentTime - info.chapters[1].start) < 0.1)
    try await player.seek(toChapter: 0)
    try await player.select(.audio, id: french.id)
    try await player.select(.subtitle, id: text.id)
    player.play()
    try await wait(player) { player.caption == "First line" }
    player.pause()
    try await player.seek(to: 2.5)
    #expect(player.state == .paused)
    #expect(player.media?.tracks.first(where: { $0.id == french.id })?.selected == true)
    try await wait(player) { player.caption == "Second line" }
    let external = Data("WEBVTT\n\n00:02.000 --> 00:03.000\nこんにちは".utf8)
    try await player.setSubtitles(external)
    #expect(player.caption == "こんにちは")
    try await wait(player) { player.progress.compositedFrames > 0 }
    player.subtitleDelay = 2
    #expect(player.caption == nil)
    player.subtitleDelay = 0
    try await player.setSubtitles(nil)
    #expect(player.caption == "Second line")
    try await player.select(.subtitle, id: nil)
    #expect(player.caption == nil)
  }

  @Test(arguments: [1.5, -1.5])
  func delayedEmbeddedCaptionsAfterPausedSeeks(_ delay: Double) async throws {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let media = try await XVPMedia.inspect(url)
    var options = XVPOptions()
    options.subtitleTrack = try #require(media.tracks.first { $0.kind == .subtitle }).id
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    player.subtitleDelay = delay
    try await player.open(url, decoding: .software, options: options)
    let worker = try #require(player.software?.worker)

    // The first cue ends at 1.8 s. The second does not arrive until 2.1 s,
    // well beyond normal renderer lookahead when paused at 1 s.
    let time = delay > 0 ? 2.5 : 1.0
    let expected = delay > 0 ? "First line" : "Second line"
    for pass in 0...2 {
      let blank = pass == 1
      let target = blank ? (delay > 0 ? 0.5 : 2.9) : time
      #if DEBUG && (os(iOS) || os(tvOS))
        var firstComposited: Bool?
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard output === player?.software, sample.imageBuffer != nil,
            output.videoFrames == 1, firstComposited == nil
          else { return }
          firstComposited = output.progress.compositedFrames == 1
        }
        defer { SoftwareOutput.observeSubmission = nil }
      #endif
      try await player.seek(to: target)
      try await wait(player) { player.progress.videoFrames >= 2 }
      #expect(player.state == .paused)
      #expect(player.software?.worker == worker)
      #expect(abs(player.currentTime - target) < 0.1)
      #expect(player.caption == (blank ? nil : expected))
      #expect((player.progress.compositedFrames > 0) == !blank)
      #if DEBUG && (os(iOS) || os(tvOS))
        #expect(firstComposited == !blank)
      #endif
    }
  }

  @Test(arguments: ["ass", "sup", "dvdsub", "dvbsub"])
  func composedSubtitles(_ format: String) async throws {
    let url = try #require(Bundle.module.url(forResource: format, withExtension: "mkv"))
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(url)
    let track = try #require(player.media?.tracks.first { $0.kind == .subtitle })
    try await player.select(.subtitle, id: track.id)
    player.play()
    try await wait(player) { player.progress.compositedFrames > 1 }
    #expect(player.software?.audio == nil)
    if format == "ass" {
      #expect(player.caption?.contains("Yellow") == true)
    } else {
      #expect(player.caption == nil)
    }
    player.pause()
    try await player.select(.subtitle, id: nil)
    #expect(player.progress.compositedFrames == 0)
  }

  @Test(arguments: ["ass", "sup", "dvdsub", "dvbsub"])
  func subtitlePixels(_ format: String) async throws {
    let url = try #require(Bundle.module.url(forResource: format, withExtension: "mkv"))
    let info = try await XVPMedia.inspect(url)
    var options = XVPOptions()
    options.subtitleTrack = try #require(info.tracks.first { $0.kind == .subtitle }).id
    for time in [0.5, 3.8] {
      let plain = try await XVPMedia.thumbnail(url, at: time)
      let marked = try await XVPMedia.thumbnail(url, at: time, options: options)
      let a = try #require(plain.dataProvider?.data) as Data
      let b = try #require(marked.dataProvider?.data) as Data
      #expect(plain.width == marked.width)
      #expect(plain.height == marked.height)
      let changed = zip(a, b).filter { abs(Int($0.0) - Int($0.1)) > 20 }.count
      if time < 1 { #expect(changed > 32) } else { #expect(changed == 0) }
    }
  }

  @Test func attachedFontAndKaraoke() async throws {
    let url = try #require(Bundle.module.url(forResource: "karaoke", withExtension: "mkv"))
    let info = try await XVPMedia.inspect(url)
    var options = XVPOptions()
    options.subtitleTrack = try #require(info.tracks.first { $0.kind == .subtitle }).id
    // The synthetic font maps A to a solid rectangle. A system fallback
    // leaves holes. A karaoke sweep changes the fill from red to white.
    for time in [0.25, 2.75] {
      let frame = try await XVPMedia.thumbnail(url, at: time, options: options)
      let rgb = CGColorSpaceCreateDeviceRGB()
      let context = try #require(
        CGContext(
          data: nil, width: 128, height: 72, bitsPerComponent: 8,
          bytesPerRow: 512, space: rgb, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      context.draw(frame, in: CGRect(x: 0, y: 0, width: 128, height: 72))
      let bytes = try #require(context.data).assumingMemoryBound(to: UInt8.self)
      var matches = 0
      for y in 30..<42 {
        for x in 36..<92 where abs(x - 64) > 4 {
          let i = 4 * (y * 128 + x)
          let green = bytes[i + 1]
          if bytes[i] > 180 && (time < 1 ? green < 80 : green > 180) { matches += 1 }
        }
      }
      #expect(matches > 480)
    }
  }

  @Test func externalASS() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let script = try #require(Bundle.module.url(forResource: "Styled", withExtension: "ass"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: .software)
    try await player.setSubtitles(Data(contentsOf: script))
    try await player.seek(to: 1.25)
    try await wait(player) { player.progress.compositedFrames > 0 }
    #expect(player.caption == "Yellow\nItalic")
    try await player.seek(to: 3.75)
    #expect(player.caption == nil)
    #expect(player.progress.compositedFrames == 0)
  }

  @Test func repeatOneKeepsIdentityUntilExplicitNavigation() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let queue = XVPQueue([.init(clip), .init(clip)])
    defer { queue.removeAll() }
    queue.player.isMuted = true
    queue.repeatMode = .one
    try await queue.play(at: 0)
    try queue.move(from: 0, to: 1)
    try await queue.player.seek(to: 3.6)
    try await wait(queue.player) { queue.player.state == .playing && queue.player.currentTime < 1 }
    #expect(queue.index == 1)
    #expect(try await !queue.next())
    #expect(try await queue.previous())
    #expect(queue.index == 0)
    queue.repeats = true
    #expect(queue.repeatMode == .all)
    #expect(try await queue.previous())
    #expect(queue.index == 1)
  }

  @Test func queueAdvancesOnce() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let queue = XVPQueue([.init(clip), .init(clip)])
    queue.player.isMuted = true
    defer { queue.removeAll() }
    try await queue.play(at: 0)
    try await queue.player.seek(to: 3.7)
    try await wait(queue.player) { queue.index == 1 && queue.player.currentTime > 0.05 }
    #expect(queue.player.state == .playing)
  }

  @Test func outputFormatsAndInterruptions() async throws {
    let url = try #require(Bundle.module.url(forResource: "Deep", withExtension: "mkv"))
    let player = XVPPlayer(handleAudioInterruptions: true)
    defer { player.close() }
    player.isMuted = true
    var options = XVPOptions()
    options.surround = true
    try await player.open(url, autoplay: true, options: options)
    try await wait(player) { player.progress.videoFrames > 0 && player.progress.audioBuffers > 0 }
    #expect(player.progress.outputChannels == 6)
    #expect(player.progress.pixelFormat == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
    player.interruption(began: true, resume: false)
    #expect(player.state == .paused)
    player.interruption(began: false, resume: true)
    #expect(player.wantsPlayback)
    player.interruption(began: true, resume: false)
    player.pause()
    player.interruption(began: false, resume: true)
    #expect(!player.wantsPlayback)
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    try await player.open(clip, autoplay: true, decoding: .software, options: options)
    try await wait(player) { player.currentTime > 0.25 && player.progress.videoFrames > 1 }
    let old = player.software
    player.pause()
    let position = player.currentTime
    #if os(macOS)
      player.resetSampleOutput()
    #else
      NotificationCenter.default.post(
        name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
    #endif
    try await wait(player) { player.software !== old && player.software?.ready == true }
    #expect(player.state == .paused)
    #expect(abs(player.currentTime - position) < 0.1)
    print("VideoToolbox output: \(player.progress.usesVideoToolbox)")
  }

  @Test func frozenSampleClockRebuildsOutput() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    player.volume = 0.25
    try await player.open(clip, autoplay: true, decoding: .software)
    try await wait(player) { player.currentTime > 0.15 }
    let old = try #require(player.software)
    old.setRate(0)
    let frozen = old.position
    try await wait(player, timeout: .seconds(10)) {
      player.software !== old && player.currentTime > frozen + 0.2
    }
    #expect(player.software?.audio?.volume == 0.25)
    #expect(player.software?.audio?.isMuted == true)
    #expect(player.reconnectAttempts == 0)
  }

  #if os(macOS)
    @Test(arguments: [false, true])
    func pausedInlinePictureCanStepAndResume(_ hardware: Bool) async throws {
      let url = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = hardware
      try await player.open(url, decoding: .software, options: options)
      let output = try #require(player.software)
      let host = CALayer()
      host.addSublayer(output.layer)
      defer { output.layer.removeFromSuperlayer() }
      try await player.seek(to: 1)
      try await wait(player) { output.videoFrames > 0 }
      try await Task.sleep(for: .milliseconds(200))
      #expect(output.progress.usesVideoToolbox == hardware)
      #expect(output.videoFrames == 1)
      #expect(output.clockRate == 0)
      let next = try #require(try await player.stepForward())
      #expect(next > 1)
      #expect(output.videoFrames == 2)
      player.play()
      try await wait(player) {
        player.currentTime > next + 0.3 && output.videoFrames > 3 && output.audioBuffers > 3
      }
      player.pause()
      try await player.seek(to: 0.25)
      try await wait(player) { output.videoFrames > 0 }
      #expect(output.videoFrames == 1)
      #expect(player.state == .paused)
    }

    @Test func forwardSeekHoldsRendererUntilRefill() async throws {
      let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(url, decoding: .software)
      try await wait(player) { player.progress.videoFrames >= 2 }
      let output = try #require(player.software)
      let timebase = output.layer.sampleBufferRenderer.timebase
      let held = CMTimebaseGetTime(timebase)
      // No suspension between these calls. The main actor has not pumped
      // a replacement sample, even if the worker has already decoded one.
      for target in [2.6, 1.2] {
        try #require(output.seek(to: target))
        #expect(CMTimebaseGetTime(timebase) == held)
        #expect(output.position == target)
        #expect(!output.ready)
      }
      try await wait(player) { output.ready && output.videoFrames > 0 }
      #expect(abs(CMTimebaseGetTime(timebase).seconds - 1.2) < 0.09)
      try await player.seek(to: 0.3)
      #expect(abs(output.position - 0.3) < 0.09)
    }
  #endif

  @Test func pausedSeekFlushesOldFrames() async throws {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(url)
    let renderer = try #require(player.software)
    let worker = renderer.worker
    for time in [2.6, 0.3, 1.2, 3.3, 0.8] {
      try await player.seek(to: time)
      try await wait(player) { player.progress.firstVideoTime != nil }
      #expect(renderer.worker == worker)
      #expect(player.software === renderer)
      let first = try #require(player.progress.firstVideoTime)
      #expect(abs(first - time) < 0.09)
      #expect(player.requestedPosition == nil)
      #expect(player.state == .paused)
    }
    let (started, signal) = AsyncStream<Void>.makeStream()
    let old = Task {
      signal.finish()
      try await player.seek(to: 2.8)
    }
    for await _ in started {}
    try await player.seek(to: 0.5)
    _ = try? await old.value
    #expect(abs(player.currentTime - 0.5) < 0.09)
    // A seek that arrives before the last one has landed replaces it in the
    // same decoder. Reopening the source for each would stall a scrub.
    #expect(renderer.worker == worker)
    let burst = [3.1, 0.2, 2.2, 1.6].map { time in Task { try await player.seek(to: time) } }
    for seek in burst { _ = try? await seek.value }
    try await wait(player) { player.progress.firstVideoTime != nil }
    #expect(renderer.worker == worker)
    #expect(player.requestedPosition == nil)
    #expect([3.1, 0.2, 2.2, 1.6].contains { abs(player.currentTime - $0) < 0.09 })
    try await player.shutdown()
  }

  @Test func seekToTheEndFinishes() async throws {
    let url = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(url, autoplay: true)
    let duration = try #require(player.duration)
    try await player.seek(to: duration)
    try await wait(player) { player.state == .ended }
    #expect(abs(player.currentTime - duration) < 0.1)
    #expect(player.error == nil)
    // The item plays on from an earlier position, but not for somebody who has paused.
    try await player.seek(to: 1)
    try await wait(player) { player.state == .playing }
    #expect(player.currentTime > 0.9 && player.currentTime < 2)
    try await player.seek(to: duration)
    try await wait(player) { player.state == .ended }
    player.pause()
    try await player.seek(to: 1)
    #expect(player.state == .paused)
    #expect(abs(player.currentTime - 1) < 0.09)
  }

  @Test func fileUnderrunHoldsTheClock() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let data = try Data(contentsOf: clip)
    // Once armed, bytes past the middle of the file arrive only when the gate
    // opens, as on a connection that has stopped delivering.
    enum Gate { case open, armed, blocked }
    let gate = OSAllocatedUnfairLock(initialState: Gate.open)
    let source = XVPByteSource(length: UInt64(data.count)) { offset, count in
      while offset >= 110_000
        && gate.withLock({ state in
          guard state != .open else { return false }
          state = .blocked
          return true
        })
      {
        if XVPByteSource.isReadCancelled { throw CancellationError() }
        Thread.sleep(forTimeInterval: 0.005)
      }
      let start = Int(offset)
      return data[start..<(start + min(count, 4096))]
    }
    let player = XVPPlayer()
    player.isMuted = true
    defer {
      gate.withLock { $0 = .open }
      player.close()
    }
    try await player.open(source)
    gate.withLock { $0 = .armed }
    player.play()
    try await wait(player) { player.state == .playing }
    // A busy renderer can briefly run dry before the first blocked read.
    // Start measuring only once the provider has reached the gated offset.
    try await wait(player) {
      gate.withLock { $0 == .blocked } && player.state == .buffering
        && player.software?.buffering == true
    }
    let software = try #require(player.software)
    let held = software.position
    #expect(held > 1 && held < 3)
    try await Task.sleep(for: .milliseconds(400))
    // The clock waits where the media ran out instead of playing past it.
    #expect(gate.withLock { $0 == .blocked })
    #expect(abs(software.position - held) < 0.01)
    #expect(player.state == .buffering)
    #expect(player.error == nil)
    gate.withLock { $0 = .open }
    try await wait(player) { player.state == .playing && software.position > held + 0.2 }
    try await wait(player) { player.state == .ended }
  }

  @Test func customSourceOwnershipAndShortReads() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let data = try Data(contentsOf: clip)
    let player = XVPPlayer()
    player.isMuted = true
    weak var released: XVPByteSource?
    do {
      let source = XVPByteSource(length: UInt64(data.count)) { offset, count in
        let start = Int(offset)
        return data[start..<(start + min(count, 4096))]
      }
      released = source
      try await player.open(source)
      try await player.seek(to: 1.25)
      #expect(abs(player.currentTime - 1.25) < 0.1)
    }
    try await player.shutdown()
    #expect(released == nil)
    let invalid = XVPByteSource(length: 100) { _, count in Data(count: count + 1) }
    await #expect(throws: XVPError.playbackFailed(code: -8)) { try await player.open(invalid) }
    try await player.shutdown()
  }

  @Test(arguments: [true, false])
  func blockedProviderShutdown(cooperative: Bool) async throws {
    let player = XVPPlayer()
    let started = OSAllocatedUnfairLock(initialState: false)
    let gate = DispatchSemaphore(value: 0)
    defer {
      gate.signal()
      player.close()
    }
    let opening = Task {
      let source = XVPByteSource(length: 1024) { _, _ in
        started.withLock { $0 = true }
        let deadline = ContinuousClock.now + .seconds(4)
        while ContinuousClock.now < deadline {
          if cooperative && XVPByteSource.isReadCancelled { throw CancellationError() }
          if gate.wait(timeout: .now() + .milliseconds(5)) == .success { break }
        }
        throw XVPError.invalidSource
      }
      try await player.open(source)
    }
    try await wait(player) { started.withLock { $0 } }
    if !cooperative {
      await #expect(throws: XVPError.timedOut) {
        try await player.shutdown(timeout: .milliseconds(50))
      }
      gate.signal()
    }
    try await player.shutdown(timeout: .seconds(1))
    await #expect(throws: CancellationError.self) { try await opening.value }
    #expect(player.state == .idle)
    #expect(XVPByteSource.isReadCancelled)
  }

  @Test func captionDelayPreservesAnOutstandingPausedSeek() async throws {
    enum Phase { case open, armed, blocked }
    let phase = OSAllocatedUnfairLock(initialState: Phase.open)
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let data = try Data(contentsOf: clip)
    let source = XVPByteSource(length: UInt64(data.count)) { offset, count in
      let wait = phase.withLock { state in
        // The target keyframe starts at byte 160421. Startup reads must not
        // trip this gate before the seek is in progress.
        guard state == .armed, offset >= 110_000 else { return false }
        state = .blocked
        return true
      }
      if wait {
        let deadline = ContinuousClock.now + .seconds(4)
        while phase.withLock({ $0 == .blocked }) && ContinuousClock.now < deadline {
          if XVPByteSource.isReadCancelled { throw CancellationError() }
          Thread.sleep(forTimeInterval: 0.005)
        }
      }
      let start = Int(offset)
      return data[start..<(start + min(count, 4096))]
    }
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(source)
    try await player.setSubtitles(Data("WEBVTT\n\n00:02.000 --> 00:03.000\nShifted".utf8))
    let worker = try #require(player.software?.worker)
    phase.withLock { $0 = .armed }
    let seek = Task { try await player.seek(to: 3.5) }
    try await wait(player) { phase.withLock { $0 == .blocked } }
    #expect(player.requestedPosition == 3.5)
    player.subtitleDelay = 1
    phase.withLock { $0 = .open }
    try await seek.value
    try await wait(player) { player.progress.compositedFrames > 0 }
    #expect(player.caption == "Shifted")
    #expect(abs(player.currentTime - 3.5) < 0.1)
    #expect(player.software?.worker == worker)
    #expect(player.state == .paused)

    // A later explicit navigation also supersedes a deferred caption refresh.
    player.subtitleDelay = 0
    try await player.seek(to: 0.5)
    #expect(abs(player.currentTime - 0.5) < 0.1)
    #expect(player.caption == nil)
  }

  @Test func closeWhileSeekIsReading() async throws {
    enum Phase { case opening, seeking, blocked }
    let phase = OSAllocatedUnfairLock(initialState: Phase.opening)
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let data = try Data(contentsOf: clip)
    let source = XVPByteSource(length: UInt64(data.count)) { offset, count in
      if phase.withLock({ $0 == .seeking }) {
        phase.withLock { $0 = .blocked }
        let deadline = ContinuousClock.now + .seconds(4)
        while !XVPByteSource.isReadCancelled && ContinuousClock.now < deadline {
          Thread.sleep(forTimeInterval: 0.005)
        }
        throw CancellationError()
      }
      let start = Int(offset)
      return data[start..<(start + min(count, 4096))]
    }
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(source)
    phase.withLock { $0 = .seeking }
    let seeking = Task { try await player.seek(to: 3.5) }
    try await wait(player) { phase.withLock { $0 == .blocked } }
    try await player.shutdown(timeout: .seconds(1))
    await #expect(throws: CancellationError.self) { try await seeking.value }
    #expect(player.state == .idle)
  }

  /// Run separately to keep allocation measurements independent of the matrix.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_SOAK"] == "1"))
  func repeatedTeardown() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let script = try #require(Bundle.module.url(forResource: "Styled", withExtension: "ass"))
    let bytes = try Data(contentsOf: clip)
    let captions = try Data(contentsOf: script)
    let capture = ProcessInfo.processInfo.environment["XVP_MEMGRAPH"] == "1"
    for cycle in 1...100 {
      weak var released: XVPPlayer?
      weak var renderer: SoftwareOutput?
      weak var provider: XVPByteSource?
      do {
        let player = XVPPlayer(handleAudioInterruptions: true)
        player.isMuted = true
        let source = XVPByteSource(data: bytes)
        released = player
        provider = source
        try await player.open(source, autoplay: true)
        if cycle.isMultiple(of: 2) { try await player.setSubtitles(captions) }
        try await player.seek(to: 1.25)
        renderer = player.software
        try await wait(player) { player.currentTime > 1.35 }
        try await player.shutdown(timeout: .seconds(2))
      }
      try #require(released == nil && renderer == nil && provider == nil)
      if [10, 50, 100].contains(cycle) {
        try await Task.sleep(for: .milliseconds(250))
        print("XVP SOAK", cycle, ProcessInfo.processInfo.processIdentifier)
        if capture { try await Task.sleep(for: .seconds(6)) }
      }
    }
  }

  func wait(
    _ player: XVPPlayer, timeout: Duration = .seconds(7), until condition: () -> Bool
  ) async throws {
    let end = ContinuousClock.now + timeout
    while !condition() {
      if let error = player.error { throw error }
      guard ContinuousClock.now < end else { throw XVPError.timedOut }
      try await Task.sleep(for: .milliseconds(20))
    }
  }

  @Test func playlistInventoryAndQueueEditing() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    try FileManager.default.copyItem(at: clip, to: root.appending(path: "Local movie.mp4"))
    try FileManager.default.createSymbolicLink(
      at: root.appending(path: "escape.mp4"), withDestinationURL: clip)
    let url = root.appending(path: "sources.m3u")
    let manifest = """
      #EXTM3U
      #EXTINF:-1 tvg-name="One, two",First title
      Local movie.mp4
      escape.mp4
      https://user:password@invalid.example/media
      #EXTINF:-1,Channel
      https://example.invalid/channel.ts
      #EXTINF:-1,Replay
      Local movie.mp4
      """
    try manifest.write(to: url, atomically: true, encoding: .utf8)
    var options = XVPOptions()
    options.headers["Authorization"] = "Bearer fixture"
    let entries = try await XVPQueue.playlist(url, options: options)
    try #require(entries.map(\.title) == ["First title", "Channel", "Replay"])
    #expect(entries.allSatisfy { $0.options.headers.isEmpty })
    let queue = XVPQueue(entries)
    queue.player.isMuted = true
    defer { queue.removeAll() }
    try await queue.play(at: 0)
    try queue.move(from: 0, to: 2)
    #expect(queue.index == 2)
    #expect(try queue.remove(at: 0).title == "Channel")
    #expect(queue.index == 1)
    #expect(try await queue.next() == false)
    #expect(try await queue.previous())
    #expect(queue.index == 0)
    try queue.remove(at: 0)
    #expect(queue.index == nil)
    #expect(queue.player.state == .idle)
    try "#EXTM3U\n#EXT-X-TARGETDURATION:2\nfragment.ts".write(
      to: url, atomically: true, encoding: .utf8)
    await #expect(throws: XVPError.playbackFailed(code: -1)) { try await XVPQueue.playlist(url) }
  }

  @Test func plsPlaylistResolvesSafeFilesInNumericOrder() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    try FileManager.default.copyItem(at: clip, to: root.appending(path: "Local movie.mp4"))
    let url = root.appending(path: "stations.PLS")
    let manifest = """
      [playlist]
      NumberOfEntries=4
      File4=https://example.invalid/radio?channel=abc
      Title4=Station
      File3=https://user:password@example.invalid/hidden
      File1=../outside.mp4
      Title2=Film
      File2=Local movie.mp4
      Length2=4
      Version=2
      """
    try manifest.write(to: url, atomically: true, encoding: .utf8)
    var options = XVPOptions()
    options.headers["Authorization"] = "Bearer fixture"
    let entries = try await XVPQueue.playlist(url, options: options)
    #expect(entries.map(\.title) == ["Film", "Station"])
    #expect(entries.allSatisfy { $0.options.headers.isEmpty })
    let player = XVPPlayer()
    defer { player.close() }
    try await player.open(url)
    #expect(player.state == .paused)
    #expect(player.duration != nil)
  }

  @Test func localPlaylistAndTeardown() async throws {
    let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    try FileManager.default.copyItem(at: clip, to: root.appending(path: "Movie.mp4"))
    let list = root.appending(path: "list.m3u")
    try "#EXTM3U\nMovie.mp4\n".write(to: list, atomically: true, encoding: .utf8)
    let player = XVPPlayer()
    let stream = player.events()
    let events = Task {
      var closed: Set<UUID> = []
      for await event in stream {
        if event.kind == .finished(.closed) {
          #expect(closed.insert(event.generation).inserted)
          if closed.count == 12 { break }
        }
      }
      return closed.count
    }
    defer { events.cancel() }
    for _ in 0..<12 {
      try await player.open(list)
      #expect(!player.isLive)
      #expect(player.usesSoftwareDecoding)
    }
    try await player.shutdown()
    player.close()
    await Task.yield()
    events.cancel()
    #expect(await events.value == 12)
  }
}
