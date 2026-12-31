import AVFoundation
import Testing
import XVPBridge

@testable import XVP

extension CodecTests {
  @Test func thumbnailSlotsIncludeDecodersStillClosing() async throws {
    let file = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    // Keep six readers paused with full queues, leaving just the two thumbnail slots.
    var readers: [UInt64] = []
    defer { readers.forEach(xvp_apple_v1_stop) }
    for _ in 0..<6 {
      let id = file.absoluteString.withCString { xvp_apple_v1_decode($0, 0) }
      try #require(id != 0)
      readers.append(id)
    }
    try await withThrowingTaskGroup(of: Void.self) { batch in
      for _ in 0..<32 {
        batch.addTask {
          let image = try await XVPMedia.thumbnail(file, at: 0, maximumSize: 64)
          #expect(image.width == 64)
        }
      }
      try await batch.waitForAll()
    }
    #expect(readers.allSatisfy { xvp_apple_v1_finished($0) == 0 })
  }

  @Test func leavingAFolderCancelsWaitingThumbnails() async throws {
    let file = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    for _ in 0..<4 {
      try await withThrowingTaskGroup(of: Bool.self) { batch in
        for _ in 0..<64 {
          batch.addTask {
            do {
              _ = try await XVPMedia.thumbnail(file, at: 1.5, maximumSize: 64)
              return true
            } catch is CancellationError {
              return false
            }
          }
        }
        let first = try await batch.next()
        #expect(first == true)
        batch.cancelAll()
        var cancelled = 0
        for try await finished in batch where !finished { cancelled += 1 }
        #expect(cancelled > 0)
      }
    }
    #expect(try await XVPMedia.thumbnail(file, at: 1.5, maximumSize: 64).width == 64)
  }

  @Test func aFolderOfThumbnailsLeavesRoomForPlayback() async throws {
    let file = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(file, decoding: .software)
    let connection = player.connection
    let time = player.currentTime
    let count = await withTaskGroup(of: Bool.self) { batch in
      for index in 0..<48 {
        batch.addTask {
          let size = index.isMultiple(of: 2) ? 64 : 96
          let picture = try? await XVPMedia.thumbnail(file, at: 1.5, maximumSize: size)
          return picture?.width == size
        }
      }
      var finished = 0
      for await matched in batch where matched { finished += 1 }
      return finished
    }
    #expect(count == 48)
    #expect(player.connection == connection && player.currentTime == time)
    #expect(player.state == .paused)
  }

  #if os(macOS) || (os(tvOS) && targetEnvironment(simulator))
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_TRICK"] != nil),
      arguments: [XVPPlayer.Decoding.native, .software])
    func sparsePreviewPictures(_ route: XVPPlayer.Decoding) async throws {
      let folder = try #require(ProcessInfo.processInfo.environment["XVP_TRICK"])
      let root = URL(filePath: folder, directoryHint: .isDirectory)
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(root.appending(path: "bframes.mp4"), decoding: route)
      let connection = try #require(player.connection)
      let worker = player.previewWorker
      var frames: [XVPPreviewTrack.Frame] = []
      for i in 0..<10 {
        let start = Double(i) / 2
        let image = try await XVPMedia.thumbnail(
          root.appending(path: "trick.mp4"), at: start, maximumSize: 176)
        try #require(try stamp(image) == i * 12)
        frames.append(.init(start..<(start + 0.5), image: image))
      }
      try player.setPreviewTrack(XVPPreviewTrack(frames))
      for i in (0..<120).reversed() {
        let preview = try await player.scrubPreview(at: Double(i) / 24)
        try #require(try stamp(preview) == i / 12 * 12)
      }
      try #require(player.state == .paused && player.currentTime == 0)
      player.play()
      try await wait(player) { player.currentTime > 0.2 }
      let start = player.currentTime
      for i in 0..<120 {
        let preview = try await player.scrubPreview(at: Double(i) / 24)
        try #require(try stamp(preview) == i / 12 * 12)
      }
      try await wait(player) { player.currentTime >= start + 0.15 }
      #expect(player.connection == connection && player.previewWorker == worker)
      #expect(player.reconnectAttempts == 0 && player.currentTime < 2)
      try await player.shutdown(timeout: .seconds(2))
    }
  #endif

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func localPreviewLeavesPlaybackAlone(_ decoding: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: decoding)
    let id = player.connection
    let item = player.output.currentItem
    let worker = player.software?.worker
    let position = player.currentTime
    let first = try #require(try await player.scrubPreview(at: 0.1))
    let last = try #require(try await player.scrubPreview(at: 3.5))
    #expect(first.width <= 240 && first.height <= 240)
    let a = try #require(first.dataProvider?.data) as Data
    let b = try #require(last.dataProvider?.data) as Data
    let changed = zip(a, b).filter { abs(Int($0.0) - Int($0.1)) > 20 }.count
    #expect(changed > 32)
    #expect(player.currentTime == position && player.state == .paused)
    #expect(player.connection == id)
    #expect(player.software?.worker == worker)
    #expect(player.output.currentItem === item)
    let duration = try #require(player.duration)
    for invalid in [Double.nan, -Double.infinity, -1, duration, duration + 1] {
      await #expect(throws: XVPError.seekUnavailable) { try await player.scrubPreview(at: invalid) }
    }
    let track = try XVPPreviewTrack([.init(0..<1, image: last), .init(1..<2, image: first)])
    try player.setPreviewTrack(track)
    let before = player.previewWorker
    #expect(try await player.scrubPreview(at: 0.999) === last)
    #expect(try await player.scrubPreview(at: 1) === first)
    #expect(try await player.scrubPreview(at: 2) == nil)
    #expect(player.previewWorker == before)
    let invalid = try XVPPreviewTrack([.init(0..<(duration + 1), image: last)])
    #expect(throws: XVPError.seekUnavailable) { try player.setPreviewTrack(invalid) }
    #expect(try await player.scrubPreview(at: 1) === first)
    try player.setPreviewTrack(nil)
    player.play()
    try await wait(player) { player.state == .playing && player.currentTime > 0.1 }
    let time = player.currentTime
    #expect(try await player.scrubPreview(at: 3) != nil)
    try await wait(player) { player.currentTime > time + 0.1 }
    #expect(player.currentTime < 2 && player.wantsPlayback)
    #expect(player.connection == id)
    #expect(player.reconnectAttempts == 0)
    try player.setPreviewTrack(track)
    try await player.open(clip, decoding: decoding)
    #expect(player.previewTrack == nil)
    try await player.shutdown()
    #expect(xvp_apple_v1_finished(player.previewWorker) != 0)
  }

  @Test func scrubPreviewSupersessionAndRelease() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(clip, decoding: .software)
    let active = try #require(player.software?.worker)
    let cancelled = Task { try await player.scrubPreview(at: 2.5) }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    #expect(player.previewWorker == 0)
    // Task scheduling order need not match array order. Record the order
    // of entry on the same actor as the synchronous request registration.
    var entered: [Int] = []
    let requests = (0..<100).map { index in
      Task {
        entered.append(index)
        return try await player.scrubPreview(at: Double(index) * 0.03)
      }
    }
    var finished: [Int] = []
    for (index, request) in requests.enumerated() {
      do {
        let image = try await request.value
        #expect(image != nil)
        finished.append(index)
      } catch is CancellationError {}
    }
    #expect(entered.count == 100)
    #expect(finished == Array(entered.suffix(1)))
    #expect(player.software?.worker == active && player.currentTime < 0.05)
    let previous = player.previewWorker
    let pending = Task { try await player.scrubPreview(at: 3.5) }
    let deadline = ContinuousClock.now + .seconds(2)
    while player.previewWorker == previous && ContinuousClock.now < deadline { await Task.yield() }
    let retired = player.previewWorker
    try #require(retired != previous)
    #expect(xvp_apple_v1_finished(previous) != 0)
    try await player.open(clip, decoding: .native)
    await #expect(throws: CancellationError.self) { try await pending.value }
    try await player.shutdown(timeout: .seconds(3))
    #expect(xvp_apple_v1_finished(retired) != 0)
    #expect(player.state == .idle)
  }

  @Test func previewTrackLimits() throws {
    func image(_ size: Int) throws -> CGImage {
      let context = try #require(
        CGContext(
          data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: size * 4,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      return try #require(context.makeImage())
    }
    let small = try image(64)
    let large = try image(512)
    let huge = try image(513)
    func frames(_ n: Int, _ picture: CGImage) -> [XVPPreviewTrack.Frame] {
      (0..<n).map { .init(Double($0)..<Double($0 + 1), image: picture) }
    }
    let track = try XVPPreviewTrack(frames(128, small))
    #expect(track.image(at: 127) === small)
    #expect(track.image(at: .nan) == nil)
    #expect(try XVPPreviewTrack(frames(32, large)).image(at: 31) === large)
    for list in [
      [], frames(129, small), frames(33, large), frames(1, huge),
      [.init(0..<0, image: small)], [.init(-1..<1, image: small)],
      [.init(0..<Double.infinity, image: small)],
      [.init(0..<2, image: small), .init(1..<3, image: large)],
    ] {
      #expect(throws: XVPError.invalidSource) { try XVPPreviewTrack(list) }
    }
  }
}
