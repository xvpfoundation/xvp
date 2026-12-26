import AVFoundation
import CryptoKit
import Testing
import XVP

// Fixed small conformance clips only. Compare full planes without stride
// padding and complete stereo sample frames without packet boundaries.
private struct ContentInput: Decodable, Sendable {
  let path, sha256: String
  let width, height, rate, frames, blocks, samples: Int
}

private actor PackedOutput {
  let input: ContentInput
  var pictures = Data()
  var sound = Data()

  init(_ input: ContentInput) { self.input = input }

  func append(_ sample: sending XVPDecodedSample) throws -> Bool {
    switch sample {
    case .video(let buffer, let hardware):
      let image = try #require(buffer.imageBuffer)
      let width = input.width
      let height = input.height
      try #require(!hardware && width > 0 && height > 0)
      try #require(CVPixelBufferGetWidth(image) == width && CVPixelBufferGetHeight(image) == height)
      try #require(
        CVPixelBufferGetPixelFormatType(image) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
      try #require(pictures.count < input.frames * width * height * 3 / 2)
      try #require(CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess)
      defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
      for plane in 0...1 {
        let start = try #require(CVPixelBufferGetBaseAddressOfPlane(image, plane))
        let stride = CVPixelBufferGetBytesPerRowOfPlane(image, plane)
        let rows = CVPixelBufferGetHeightOfPlane(image, plane)
        try #require(stride >= width && rows == (plane == 0 ? height : height / 2))
        for row in 0..<rows {
          pictures.append(
            start.advanced(by: row * stride).assumingMemoryBound(to: UInt8.self), count: width)
        }
      }
    case .audio(let buffer):
      let format = try #require(buffer.formatDescription?.audioStreamBasicDescription)
      try #require(format.mSampleRate == Double(input.rate) && format.mChannelsPerFrame == 2)
      try #require(
        format.mFormatID == kAudioFormatLinearPCM && format.mBytesPerFrame == 4
          && format.mBitsPerChannel == 16)
      try #require(format.mFormatFlags & kAudioFormatFlagIsSignedInteger != 0)
      let count = buffer.numSamples * 4
      try #require(count > 0 && sound.count + count <= input.samples * 4)
      try buffer.withAudioBufferList { list, _ in
        try #require(list.count == 1 && Int(list[0].mDataByteSize) == count)
        let start = try #require(list[0].mData)
        sound.append(start.assumingMemoryBound(to: UInt8.self), count: count)
      }
    }
    return true
  }

  func save(_ report: XVPDecodeReport, to output: URL) throws {
    try #require(
      report.reachedEnd && report.videoFrames == input.frames && report.audioBuffers == input.blocks
    )
    try #require(pictures.count == input.width * input.height * input.frames * 3 / 2)
    try #require(sound.count == input.samples * 4)
    try pictures.write(to: output.appendingPathExtension("nv12"), options: .withoutOverwriting)
    try sound.write(to: output.appendingPathExtension("pcm"), options: .withoutOverwriting)
  }
}

struct ContentTests {
  @Test(.timeLimit(.minutes(2)))
  func packedOutput() async throws {
    let path = try #require(ProcessInfo.processInfo.environment["XVP_CONTENTS"])
    let url = URL(filePath: path)
    let inputs = try JSONDecoder().decode([ContentInput].self, from: Data(contentsOf: url))
    try #require(inputs.count == 4)
    var options = XVPOptions()
    options.hardware = false
    for (index, input) in inputs.enumerated() {
      let file = URL(filePath: input.path)
      let digest = SHA256.hash(data: try Data(contentsOf: file))
      try #require(digest.map { String(format: "%02x", $0) }.joined() == input.sha256)
      let sink = PackedOutput(input)
      let report = try await XVPMedia.consumeSamples(file, options: options) {
        try await sink.append($0)
      }
      try await sink.save(
        report, to: url.deletingLastPathComponent().appending(path: String(index)))
    }
  }
}
