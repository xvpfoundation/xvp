import Foundation
import Testing
import XVPBridge

@testable import XVP

#if os(iOS) || os(tvOS)
  import UIKit
#endif

extension CodecTests {
  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func memoryWarningDuringPlayback(_ path: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: path)
    let session = player.connection
    let worker = player.software?.worker
    let item = player.output.currentItem
    let position = player.currentTime
    let image = try #require(try await player.scrubPreview(at: 0.5))
    let before = try #require(footprint())
    var peak = before
    func warning() {
      #if os(iOS) || os(tvOS)
        NotificationCenter.default.post(
          name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
      #else
        player.prefersPictureReserve = true
        player.prefersLiveDASHReserve = true
        player.relieveMemoryPressure()
        #expect(!player.prefersPictureReserve && !player.prefersLiveDASHReserve)
      #endif
    }
    // Arrange delivery in the same actor turn as reader registration.
    for n in 0..<12 {
      let previous = player.previewWorker
      let pending = Task { try await player.scrubPreview(at: 3 - Double(n) / 10) }
      let deadline = ContinuousClock.now + .seconds(2)
      while previous == player.previewWorker && ContinuousClock.now < deadline {
        await Task.yield()
      }
      let reader = player.previewWorker
      try #require(reader != previous)
      peak = max(peak, try #require(footprint()))
      warning()
      await #expect(throws: CancellationError.self) { try await pending.value }
      try await wait(player, timeout: .seconds(2)) { xvp_apple_v1_finished(reader) != 0 }
      #expect(player.currentTime == position && player.state == .paused)
      #expect(player.software?.worker == worker && player.output.currentItem === item)
    }
    // Host-supplied previews are part of the presentation, not a decoder cache.
    try player.setPreviewTrack(XVPPreviewTrack([.init(0..<1, image: image)]))
    warning()
    #expect(try await player.scrubPreview(at: 0.5) === image)
    try player.setPreviewTrack(nil)
    player.play()
    try await wait(player) { player.state == .playing && player.currentTime > 0.1 }
    let start = player.currentTime
    for _ in 0..<8 { warning() }
    try await wait(player) { player.state == .playing && player.currentTime > start + 0.25 }
    #expect(player.connection == session && player.reconnectAttempts == 0)
    #expect(player.software?.worker == worker && player.output.currentItem === item)
    #expect(try await player.scrubPreview(at: 2.5) != nil)
    try await player.shutdown(timeout: .seconds(2))
    let end = try #require(footprint())
    print("XVP WARNING \(path) before=\(before) sampledPeak=\(peak) after=\(end)")
  }
}
