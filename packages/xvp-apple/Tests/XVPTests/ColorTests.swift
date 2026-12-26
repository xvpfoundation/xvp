import AVFoundation
import Testing

@testable import XVP

#if DEBUG && (os(macOS) || os(tvOS) || (os(iOS) && targetEnvironment(simulator)))
  extension CodecTests {
    /// Matrix timecodes establish picture identity, even when a tone-mapped
    /// eight-bit picture would also pass. Check the original buffer tags too.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func hdrSubmissionAfterSeek() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      var options = XVPOptions()
      options.hardware = try PlaybackProbe.videoToolbox() ?? false
      for (id, transfer) in [
        ("smpte2084", kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ),
        ("arib-std-b67", kCVImageBufferTransferFunction_ITU_R_2100_HLG),
      ] {
        let url = try labURL("/media/\(id).mp4")
        var checked = 0
        var toolbox = 0
        var last = 0.0
        var mismatch = false
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, let pixels = sample.imageBuffer else { return }
          checked += 1
          if output.progress.usesVideoToolbox { toolbox += 1 }
          last = sample.presentationTimeStamp.seconds
          if CVPixelBufferGetPixelFormatType(pixels)
            != kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
          {
            mismatch = true
          }
          for (key, expected) in [
            (kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_2020),
            (kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_2020),
            (kCVImageBufferTransferFunctionKey, transfer),
          ] {
            var mode = CVAttachmentMode.shouldNotPropagate
            guard let tag = CVBufferCopyAttachment(pixels, key, &mode),
              CFEqual(tag, expected), mode == .shouldPropagate
            else {
              mismatch = true
              continue
            }
          }
        }
        try await player.open(url, decoding: .software, options: options)
        try await wait(player) { checked > 0 }
        let before = checked
        try await player.seek(to: 3.25)
        try await wait(player) { checked > before && last >= 3.2 }
        try #require(!mismatch, "Wrong pixel type or missing HDR tags for \(id)")
        try #require(toolbox == (options.hardware ? checked : 0), "Unexpected decoder for \(id)")
        print(
          "XVP COLOR \(id) BT.2020 10-bit checked=\(checked) last=\(last) host=\(PlaybackProbe.host) "
            + "VT=\(toolbox) CPUframes=\(checked - toolbox)")
        player.close()
      }
    }
  }
#endif
