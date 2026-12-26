import AVFoundation
import Testing
import os

@testable import XVP

private actor FileSink {
  private var active = false
  private(set) var received = 0
  private(set) var firstVideo: Double?
  private(set) var frames = 0
  private(set) var pcm = 0

  func submit(_ value: sending XVPDecodedSample, hold: Bool = false) async throws -> Bool {
    try #require(!active)
    active = true
    defer { active = false }
    received += 1
    if hold { try await Task.sleep(for: .seconds(5)) }
    await Task.yield()
    switch value {
    case .video(let frame, let hardware):
      try #require(!hardware && frame.imageBuffer != nil)
      if firstVideo == nil { firstVideo = frame.presentationTimeStamp.seconds }
      frames += 1
    case .audio(let sound):
      try #require(sound.numSamples > 0 && CMSampleBufferDataIsReady(sound))
      pcm += sound.numSamples
    }
    return true
  }
}

extension CodecTests {
  @Test func suspendingFileSink() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    var options = XVPOptions()
    options.hardware = false
    let sink = FileSink()
    let report = try await XVPMedia.consumeSamples(clip, options: options) {
      (item: sending XVPDecodedSample) in
      try await sink.submit(item)
    }
    #expect(report.reachedEnd && report.videoFrames == 96 && report.audioBuffers == 188)
    #expect(await sink.frames == 96)
    #expect(await sink.pcm == 192000)
    #expect(await sink.received == 284)
    let held = FileSink()
    let task = Task {
      try await XVPMedia.consumeSamples(clip, options: options) {
        (item: sending XVPDecodedSample) in
        try await held.submit(item, hold: true)
      }
    }
    defer { task.cancel() }
    let deadline = ContinuousClock.now + .seconds(2)
    while await held.received == 0 && ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(5))
    }
    try await Task.sleep(for: .milliseconds(50))
    try #require(await held.received == 1)
    task.cancel()
    await #expect(throws: CancellationError.self) { try await task.value }
    let replacement = FileSink()
    let resumed = try await XVPMedia.consumeSamples(clip, from: 1.5, options: options) {
      (item: sending XVPDecodedSample) in
      _ = try await replacement.submit(item)
      return await replacement.frames == 0
    }
    #expect(!resumed.reachedEnd && resumed.videoFrames == 1)
    let time = try #require(await replacement.firstVideo)
    #expect(abs(time - 1.5) <= 1.0 / 24)
    #expect(await held.received == 1)
  }

  @Test func independentHeadlessReaders() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: .software)
    try await player.seek(to: 1.5)
    let worker = try #require(player.software?.worker)
    let session = player.connection
    let reports = try await withThrowingTaskGroup(of: XVPDecodeReport.self) { group in
      for _ in 0..<4 {
        group.addTask {
          var settings = XVPOptions()
          settings.hardware = false
          return try await XVPMedia.decodeSamples(clip, options: settings) { _ in true }
        }
      }
      var results: [XVPDecodeReport] = []
      for try await report in group { results.append(report) }
      return results
    }
    #expect(reports.count == 4)
    for result in reports {
      #expect(result.reachedEnd && result.videoFrames == 96 && result.audioBuffers == 188)
    }
    #expect(player.connection == session && player.software?.worker == worker)
    #expect(player.state == .paused && abs(player.currentTime - 1.5) < 0.001)
    player.play()
    try await wait(player) { player.state == .playing && player.currentTime > 1.75 }
  }

  @Test func invalidHeadlessInputs() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let file = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".mp4")
    defer { try? FileManager.default.removeItem(at: file) }
    let disguised = Data(("#EXTM3U\n#EXTINF:4,Local\n" + clip.absoluteString + "\n").utf8)
    let prefix = try Data(contentsOf: clip).prefix(80)
    for input in [Data(), Data(prefix), Data(repeating: 0xff, count: 8192), disguised] {
      try input.write(to: file)
      let calls = OSAllocatedUnfairLock(initialState: 0)
      await #expect(throws: XVPError.self) {
        try await XVPMedia.decodeSamples(file) { _ in
          calls.withLock { $0 += 1 }
          return false
        }
      }
      #expect(calls.withLock { $0 } == 0)
    }
    var options = XVPOptions()
    options.headers = ["X-Test": "unused"]
    await #expect(throws: XVPError.invalidSource) {
      try await XVPMedia.probeDecoding(clip, options: options)
    }
  }

  @Test func decodeWithoutPresentation() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    var options = XVPOptions()
    options.hardware = false
    let probe = try await XVPMedia.probeDecoding(clip, options: options)
    #expect(probe.videoFrames > 0 && probe.audioBuffers > 0 && !probe.reachedEnd)
    #expect(probe.videoToolboxFrames == 0)
    #expect(probe.media.duration == 4)
    struct Capture {
      var frames = 0
      var luma: [[UInt8]] = []
      var samples = 0
      var left: [Int16] = []
    }
    let capture = OSAllocatedUnfairLock(initialState: Capture())
    let report = try await XVPMedia.decodeSamples(clip, options: options) { item in
      #expect(!Thread.isMainThread)
      switch item {
      case .video(let frame, let videoToolbox):
        #expect(!videoToolbox)
        let pixels = try #require(frame.imageBuffer)
        try #require(CVPixelBufferGetWidth(pixels) == 320 && CVPixelBufferGetHeight(pixels) == 180)
        try #require(CVPixelBufferGetPlaneCount(pixels) >= 1)
        let index = capture.withLock { state in
          defer { state.frames += 1 }
          return state.frames
        }
        try #require(abs(frame.presentationTimeStamp.seconds - Double(index) / 24) < 0.000002)
        if [0, 24, 95].contains(index) {
          try #require(CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess)
          defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
          let address = try #require(CVPixelBufferGetBaseAddressOfPlane(pixels, 0))
          let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, 0)
          var grid: [UInt8] = []
          for y in [25, 75, 125] {
            for x in [30, 110, 190, 270] {
              grid.append(address.load(fromByteOffset: y * stride + x, as: UInt8.self))
            }
          }
          capture.withLock { [grid] in $0.luma.append(grid) }
        }
      case .audio(let sample):
        let length = sample.numSamples
        let offset = capture.withLock { state in
          defer { state.samples += length }
          return state.samples
        }
        try #require(abs(sample.presentationTimeStamp.seconds - Double(offset) / 48000) < 0.00003)
        if offset <= 48000 && offset + sample.numSamples > 48011 {
          try sample.withAudioBufferList { buffers, _ in
            try #require(
              buffers.count == 1 && Int(buffers[0].mDataByteSize) == sample.numSamples * 4)
            let pcm = try #require(buffers[0].mData).assumingMemoryBound(to: Int16.self)
            let left = (48000...48011).map { pcm[2 * ($0 - offset)] }
            capture.withLock { $0.left = left }
          }
        }
      }
      return true
    }
    let data = capture.withLock { $0 }
    print(
      "XVP HEADLESS video=\(report.videoFrames) audio=\(report.audioBuffers) samples=\(data.samples) grid=\(data.luma) left=\(data.left)"
    )
    #expect(report.reachedEnd && report.videoFrames == 96 && report.audioBuffers > 0)
    #expect(report.videoToolboxFrames == 0 && report.media == probe.media)
    // Host FFmpeg extractplanes=y on pictures 0, 24 and 95 and the first
    // twelve stereo left samples at 1 s from the same unmodified fixture.
    #expect(
      data.luma == [
        [81, 146, 138, 39, 85, 175, 82, 80, 48, 127, 178, 37],
        [64, 91, 101, 33, 78, 175, 91, 140, 35, 130, 163, 32],
        [131, 142, 128, 128, 130, 95, 165, 78, 73, 119, 132, 64],
      ])
    let reference = [
      774, 1169, 1630, 2037, 2392, 2728, 3158, 3647, 3930, 4075, 4279, 4431,
    ]
    #expect(data.left.count == reference.count)
    for (got, expected) in zip(data.left, reference) { #expect(abs(Int(got) - expected) <= 1) }
    #expect(data.samples == 192000)
  }

  @Test func decodeLimitsAndCancellation() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let video = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let probe = try await XVPMedia.probeDecoding(video)
    #expect(probe.videoFrames == 1 && probe.audioBuffers == 0)
    let target = try await XVPMedia.decodeSamples(video, from: 0.68) { item in
      guard case .video(let frame, _) = item else { throw XVPError.invalidSource }
      #expect(abs(frame.presentationTimeStamp.seconds - 0.68) < 0.001)
      return false
    }
    #expect(!target.reachedEnd && target.videoFrames == 1)
    for url in [
      URL(string: "https://example.invalid/video.mp4")!, clip.appendingPathExtension("m3u8"),
    ] {
      await #expect(throws: XVPError.invalidSource) { try await XVPMedia.probeDecoding(url) }
    }
    await #expect(throws: XVPError.invalidSource) {
      try await XVPMedia.decodeSamples(clip, from: .nan) { _ in true }
    }
    enum Stop: Error { case requested }
    for _ in 0..<12 {
      await #expect(throws: Stop.self) {
        try await XVPMedia.decodeSamples(clip) { _ in throw Stop.requested }
      }
    }
    let task = Task {
      try await XVPMedia.decodeSamples(clip) { _ in
        withUnsafeCurrentTask { $0?.cancel() }
        return true
      }
    }
    await #expect(throws: CancellationError.self) { try await task.value }
    let next = try await XVPMedia.probeDecoding(clip)
    #expect(next.videoFrames > 0 && next.audioBuffers > 0)
  }
}
