import AVFoundation
import Foundation
import Testing
import XVP

// A file-only audit of a known 130-second clip. Store small picture grids
// and interleaved audio, never surfaces. Process one reader at a time.
struct LongReadTests {
  private struct Trace: Sendable {
    var grid: [UInt8] = []
    var pcm: [Int16] = []
    var frames = 0
    var worstVideo = 0.0
    var worstAudio = 0.0
    var peakAbs = 0
    var blocks = 0

    mutating func video(_ sample: CMSampleBuffer) throws {
      let pixels = try #require(sample.imageBuffer)
      try #require(
        frames < 7800 && CVPixelBufferGetWidth(pixels) == 3840
          && CVPixelBufferGetHeight(pixels) == 2160)
      try #require(
        CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
      try #require(CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess)
      defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
      let stride = CVPixelBufferGetBytesPerRowOfPlane(pixels, 0)
      let base = try #require(CVPixelBufferGetBaseAddressOfPlane(pixels, 0))
      for row in 0..<9 {
        for col in 0..<16 {
          let point = (120 + row * 240) * stride + 120 + col * 240
          grid.append(base.load(fromByteOffset: point, as: UInt8.self))
        }
      }
      let delta = abs(sample.presentationTimeStamp.seconds - Double(frames) / 60)
      try #require(delta.isFinite)
      worstVideo = max(worstVideo, delta)
      frames += 1
    }

    mutating func audio(_ sample: CMSampleBuffer) throws {
      let format = try #require(sample.formatDescription?.audioStreamBasicDescription)
      try #require(
        format.mSampleRate == 48000 && format.mChannelsPerFrame == 2 && format.mBytesPerFrame == 4
          && format.mFormatID == kAudioFormatLinearPCM
          && format.mFormatFlags & kAudioFormatFlagIsSignedInteger != 0)
      let delta = abs(sample.presentationTimeStamp.seconds - Double(pcm.count) / 96000)
      try #require(delta.isFinite)
      worstAudio = max(worstAudio, delta)
      try #require(
        (1...65536).contains(sample.numSamples) && pcm.count + 2 * sample.numSamples < 12_600_000)
      try sample.withAudioBufferList { buffers, _ in
        try #require(buffers.count == 1 && Int(buffers[0].mDataByteSize) == sample.numSamples * 4)
        let bytes = try #require(buffers[0].mData)
        let values = UnsafeBufferPointer(
          start: bytes.assumingMemoryBound(to: Int16.self), count: sample.numSamples * 2)
        pcm.append(contentsOf: values)
        for value in values { peakAbs = max(peakAbs, abs(Int(value))) }
      }
      blocks += 1
    }

    func summarize(_ name: String, _ elapsed: Duration) {
      print(
        "XVP LONG \(name) frames=\(frames) blocks=\(blocks) samples=\(pcm.count / 2) peak=\(peakAbs) videoError=\(worstVideo) audioError=\(worstAudio) elapsed=\(elapsed)"
      )
    }
  }

  private actor Consumer {
    var trace = Trace()
    func accept(_ item: sending XVPDecodedSample, hardware: Bool) async throws -> Bool {
      switch item {
      case .video(let buffer, let vt):
        try #require(vt == hardware)
        try trace.video(buffer)
        if trace.frames.isMultiple(of: 600) {
          try await Task.sleep(for: .milliseconds(50))
        }
      case .audio(let buffer):
        try trace.audio(buffer)
      }
      return true
    }
  }

  @available(macOS 26, *)
  private func native(_ file: URL) async throws -> Trace {
    var trace = Trace()
    let asset = AVURLAsset(url: file)
    for type in [AVMediaType.video, .audio] {
      let tracks = try await asset.loadTracks(withMediaType: type)
      let track = try #require(tracks.first)
      let reader = try AVAssetReader(asset: asset)
      let video =
        [
          kCVPixelBufferPixelFormatTypeKey as String:
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        ] as [String: Any]
      let audio: [String: Any] = [
        AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 16,
        AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
        AVLinearPCMIsNonInterleaved: false,
      ]
      let output = AVAssetReaderTrackOutput(
        track: track, outputSettings: type == .video ? video : audio)
      output.alwaysCopiesSampleData = false
      let provider = reader.outputProvider(for: output)
      try reader.start()
      while let next = try await provider.next() {
        try next.withUnsafeSampleBuffer { buffer in
          if type == .video { try trace.video(buffer) } else { try trace.audio(buffer) }
        }
      }
      try #require(reader.status == .completed)
    }
    return trace
  }

  private func compare(_ actual: Trace, _ reference: Trace, _ name: String) throws {
    try #require(actual.frames == 7800 && reference.frames == 7800)
    try #require(actual.grid.count == reference.grid.count && actual.grid.count == 7800 * 144)
    var errors = 0
    var largest = 0
    for (a, b) in zip(actual.grid, reference.grid) where a != b {
      errors += 1
      largest = max(largest, abs(Int(a) - Int(b)))
    }
    print("XVP LONG \(name) grid=\(actual.grid.count) mismatches=\(errors) largest=\(largest)")
    #expect(errors == 0)
    #expect(actual.worstVideo <= 0.000002 && reference.worstVideo <= 0.000002)
    #expect(actual.worstAudio <= 0.000002 && reference.worstAudio <= 0.000002)
    let count = 130 * 96000
    #expect(actual.pcm.count == count && reference.pcm.count == count)
    guard min(actual.pcm.count, reference.pcm.count) >= count else { return }
    for channel in 0...1 {
      var minimum = 1.0
      for second in 0..<130 {
        var aa = 0.0
        var bb = 0.0
        var ab = 0.0
        for i in stride(from: second * 96000 + channel, to: (second + 1) * 96000, by: 2) {
          let x = Double(actual.pcm[i])
          let y = Double(reference.pcm[i])
          aa += x * x
          bb += y * y
          ab += x * y
        }
        try #require(aa > 0 && bb > 0)
        minimum = min(minimum, ab / sqrt(aa * bb))
      }
      print("XVP LONG \(name) channel=\(channel) minCorrelation=\(minimum)")
      #expect(minimum >= 0.99)
    }
  }

  @available(macOS 26, *)
  @Test(.timeLimit(.minutes(10)))
  func compareFullRead() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["XVP_LONG_READ"])
    let file = URL(filePath: path)
    let start = ContinuousClock.now
    let reference = try await native(file)
    reference.summarize("AVAssetReader", start.duration(to: .now))
    for hardware in [false, true] {
      var options = XVPOptions()
      options.hardware = hardware
      let prefix = try await XVPMedia.probeDecoding(file, options: options)
      try #require(
        !prefix.reachedEnd && prefix.videoFrames > 0 && prefix.audioBuffers > 0
          && prefix.videoToolboxFrames == (hardware ? prefix.videoFrames : 0))
      let sink = Consumer()
      let began = ContinuousClock.now
      let result = try await XVPMedia.consumeSamples(file, options: options) {
        try await sink.accept($0, hardware: hardware)
      }
      let trace = await sink.trace
      let name = hardware ? "VideoToolbox" : "CPU"
      trace.summarize(name, began.duration(to: .now))
      try #require(
        result.reachedEnd && result.videoFrames == trace.frames
          && result.audioBuffers == trace.blocks
          && result.videoToolboxFrames == (hardware ? trace.frames : 0))
      try compare(trace, reference, name)
    }
  }
}
