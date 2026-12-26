import AVFoundation
import XVPBridge

/// A short, fixed-listener headphone mix rendered offline with Apple's HRTFHQ.
public struct XVPSpatialAudio: Sendable {
  /// One point source in metres. Positive x is right, positive y is up,
  /// and negative z is in front of the listener. Channels are zero-based.
  public struct Object: Sendable {
    fileprivate let values: [Double]
    public init(channel: Int, x: Double, y: Double, z: Double, gain: Double) {
      values = [Double(channel), x, y, z, gain]
    }
  }

  /// The finished stereo mix, for ``XVPPlayer/open(_:autoplay:options:)``.
  public let source: XVPByteSource
  /// Samples per second, as in the file: 44100 or 48000.
  public let sampleRate: Int
  /// Length of the mix in frames.
  public let frameCount: Int

  /// A local PCM file up to twelve seconds at 44.1 or 48 kHz. Map one
  /// to eight distinct channels with total linear gain at most one.
  /// No implicit normalization, resampling, or fallback to stereo panning.
  @concurrent public static func prepare(_ url: URL, objects: [Object]) async throws -> Self {
    try render(url, objects: objects)
  }

  // Schedule all mono buffers before the first offline render. Waiting
  // for a node's completion here would wait for that very render.
  private static func render(_ url: URL, objects: [Object]) throws -> Self {
    try Task.checkCancellation()
    guard url.isFileURL, (url.host ?? "").isEmpty, (1...8).contains(objects.count),
      try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
    else { throw XVPError.invalidSource }
    let file = try AVAudioFile(
      forReading: url, commonFormat: .pcmFormatFloat32, interleaved: false)
    let format = file.processingFormat
    let rate = format.sampleRate
    guard file.fileFormat.streamDescription.pointee.mFormatID == kAudioFormatLinearPCM,
      rate == 44100 || rate == 48000, (1...8).contains(format.channelCount),
      let count = UInt32(exactly: file.length), count > 0, count <= UInt32(rate) * 12
    else { throw XVPError.invalidSource }
    let records = objects.flatMap(\.values)
    var header = [UInt8](repeating: 0, count: 56)
    guard
      xvp_apple_v1_audio_scene(
        UInt32(rate), format.channelCount, count, records, UInt(objects.count), &header) == 1,
      let input = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: count),
      let mono = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1),
      let stereo = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 2),
      let block = AVAudioPCMBuffer(pcmFormat: stereo, frameCapacity: 1024)
    else { throw XVPError.invalidSource }
    try file.read(into: input, frameCount: count)
    guard input.frameLength == count, let planes = input.floatChannelData else {
      throw XVPError.invalidSource
    }

    let engine = AVAudioEngine()
    let room = AVAudioEnvironmentNode()
    engine.attach(room)
    room.outputType = .headphones
    engine.connect(room, to: engine.mainMixerNode, format: stereo)
    try engine.enableManualRenderingMode(
      .offline, format: stereo, maximumFrameCount: block.frameCapacity)
    guard
      room.applicableRenderingAlgorithms.contains(
        NSNumber(value: AVAudio3DMixingRenderingAlgorithm.HRTFHQ.rawValue))
    else { throw XVPError.invalidSource }
    var nodes: [AVAudioPlayerNode] = []
    var hasSignal = false
    for object in objects {
      try Task.checkCancellation()
      let row = object.values
      let channel = planes[Int(row[0])]
      guard let buffer = AVAudioPCMBuffer(pcmFormat: mono, frameCapacity: count),
        let plane = buffer.floatChannelData?[0]
      else { throw XVPError.invalidSource }
      buffer.frameLength = count
      for frame in 0..<Int(count) {
        let sample = channel[frame]
        guard abs(sample) <= 1 else { throw XVPError.invalidSource }
        plane[frame] = sample * Float(row[4])
        hasSignal = hasSignal || plane[frame] != 0
      }
      let node = AVAudioPlayerNode()
      engine.attach(node)
      engine.connect(node, to: room, format: mono)
      node.sourceMode = .pointSource
      node.renderingAlgorithm = .HRTFHQ
      node.position = .init(x: Float(row[1]), y: Float(row[2]), z: Float(row[3]))
      node.scheduleBuffer(buffer, completionHandler: nil)
      nodes.append(node)
    }
    try engine.start()
    defer { engine.stop() }
    for node in nodes { node.play() }
    var audio = Data(header)
    audio.reserveCapacity(56 + 8 * Int(count))
    var samples = [Float](repeating: 0, count: 2048)
    var remaining = count
    var hasOutput = false
    while remaining > 0 {
      try Task.checkCancellation()
      let size = min(remaining, block.frameCapacity)
      guard try engine.renderOffline(size, to: block) == .success,
        block.frameLength == size, let output = block.floatChannelData
      else { throw XVPError.invalidSource }
      for i in 0..<Int(size) {
        let left = output[0][i]
        let right = output[1][i]
        guard abs(left) <= 1 && abs(right) <= 1 else { throw XVPError.invalidSource }
        hasOutput = hasOutput || left != 0 || right != 0
        samples[2 * i] = left
        samples[2 * i + 1] = right
      }
      samples.withUnsafeBytes { audio.append(contentsOf: $0.prefix(Int(size) * 8)) }
      remaining -= size
    }
    // Some environments advertise an algorithm but return only zeroes.
    // Refuse ambiguous complete cancellation instead of publishing silence.
    guard !hasSignal || hasOutput else { throw XVPError.invalidSource }
    try Task.checkCancellation()
    return Self(source: XVPByteSource(data: audio), sampleRate: Int(rate), frameCount: Int(count))
  }
}
