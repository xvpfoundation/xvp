import AVFoundation
import Testing

@testable import XVP

// A readback of the live AVPlayerItem, independent of the thumbnail API.
@MainActor
struct EightTests {
  @available(iOS 26, macOS 26, tvOS 26, *)
  private func sample(_ item: AVPlayerItem, _ output: AVPlayerItemVideoOutput) throws -> Int? {
    let time = item.currentTime()
    guard time.isNumeric, output.hasNewPixelBuffer(forItemTime: time) else { return nil }
    let frame = output.pixelBufferAndDisplayTime(forItemTime: time)
    guard let image = frame.pixelBuffer else { return nil }
    let pts = frame.itemTimeForDisplay.seconds
    try #require(pts.isFinite && pts >= 0 && pts < 2 && abs(time.seconds - pts) < 0.1)
    let index = Int((24 * pts).rounded())
    try #require(index < 48)
    let values = try image.withUnsafeBuffer { buffer in
      try #require(CVPixelBufferGetWidth(buffer) == 7680 && CVPixelBufferGetHeight(buffer) == 4320)
      try #require(
        CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
      try #require(CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess)
      defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
      let y = try #require(CVPixelBufferGetBaseAddressOfPlane(buffer, 0)).assumingMemoryBound(
        to: UInt8.self)
      let uv = try #require(CVPixelBufferGetBaseAddressOfPlane(buffer, 1)).assumingMemoryBound(
        to: UInt8.self)
      let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
      let offset = 1080 * CVPixelBufferGetBytesPerRowOfPlane(buffer, 1) + 3840
      return [
        Int(y[2160 * stride + 3840]), Int(uv[offset]), Int(uv[offset + 1]),
        Int(y[4316 * stride + 7676]),
      ]
    }
    let expected = [[81, 90, 240], [145, 54, 34], [41, 240, 110], [210, 16, 146]][index / 12]
    print("XVP EIGHT frame=\(index) pts=\(pts) yuvCorner=\(values)")
    try #require(values[3] > 208)
    for (actual, target) in zip(values, expected) {
      try #require(abs(actual - target) <= 16)
    }
    return index
  }

  @Test @available(iOS 26, macOS 26, tvOS 26, *)
  func native8K() async throws {
    for plain in [false, true, true, false, false, true] {
      try await check(plain: plain)
    }
  }

  @available(iOS 26, macOS 26, tvOS 26, *)
  private func check(plain: Bool) async throws {
    let path = try #require(ProcessInfo.processInfo.environment["XVP_EIGHT"])
    let url = URL(filePath: path)
    let player = plain ? nil : XVPPlayer()
    player?.isMuted = true
    defer { player?.close() }
    try await player?.open(url, decoding: .native)
    let av = player?.output ?? AVPlayer(url: url)
    av.isMuted = true
    defer { if plain { av.replaceCurrentItem(with: nil) } }
    let item = try #require(av.currentItem)
    let ready = ContinuousClock.now + .seconds(5)
    while item.status != .readyToPlay {
      try #require(item.status != .failed && ContinuousClock.now < ready)
      try await Task.sleep(for: .milliseconds(5))
    }
    let output = AVPlayerItemVideoOutput(outputSettings: [
      kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
    ])
    item.add(output)
    defer { item.remove(output) }
    var seen: [Int] = []
    let start = ContinuousClock.now
    if let player { player.play() } else { av.play() }
    while player.map({ $0.state != .ended }) ?? (item.currentTime().seconds < 2) {
      try #require(
        item.status != .failed && player?.state != .failed && start.duration(to: .now) < .seconds(6)
      )
      if let picture = try sample(item, output) { seen.append(picture) }
      try await Task.sleep(for: .milliseconds(2))
    }
    print("XVP EIGHT plain=\(plain) frames=\(seen.count) elapsed=\(start.duration(to: .now))")
    #expect(seen == Array(0..<48))
    for (time, expected) in [(1.26, 30), (0.26, 6)] {
      if let player {
        player.pause()
        try await player.seek(to: time)
      } else {
        av.pause()
        let success = await av.seek(
          to: CMTime(seconds: time, preferredTimescale: 600), toleranceBefore: .zero,
          toleranceAfter: .zero)
        try #require(success)
      }
      let deadline = ContinuousClock.now + .seconds(3)
      var frame: Int?
      while frame == nil {
        try #require(ContinuousClock.now < deadline)
        frame = try sample(item, output)
        if frame == nil { try await Task.sleep(for: .milliseconds(5)) }
      }
      #expect(frame == expected && av.rate == 0)
      if let player { #expect(player.state == .paused) }
    }
    try await player?.shutdown(timeout: .seconds(2))
    #expect(player?.output.currentItem == nil)
  }
}
