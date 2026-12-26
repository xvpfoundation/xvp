import AVFoundation
import Testing
import VideoToolbox

@testable import XVP

extension CodecTests {
  /// AVPlayer reports an AV1 file as ready on hardware that cannot decode it,
  /// then plays the sound without a picture. Automatic decoding must notice.
  @Test func undecodableSystemVideoUsesTheReader() async throws {
    let clip = try #require(Bundle.module.url(forResource: "AV1", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, autoplay: true)
    if VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1) {
      try await wait(player) { player.currentTime > 0.2 }
    } else {
      let reader = try #require(player.software, "The system player kept a file it cannot show")
      try await wait(player) { reader.videoFrames > 0 && reader.audioBuffers > 0 }
    }
    try await player.shutdown()
  }
}
