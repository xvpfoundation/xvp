import AVFoundation
import XVPBridge

/// A short preloaded program played as a single seekable source.
public struct XVPAudioSequence: Sendable {
  /// One part of a program: a whole file, or some frames of it.
  public struct Clip: Sendable {
    fileprivate let url: URL
    fileprivate let frames: Range<Int64>?

    /// A local PCM, FLAC or Apple Lossless file. Frame offsets are zero-based.
    public init(_ url: URL, frames: Range<Int64>? = nil) {
      self.url = url
      self.frames = frames
    }
  }

  /// The joined program, for ``XVPPlayer/open(_:autoplay:options:)``.
  public let source: XVPByteSource
  /// Samples per second, as in the clips.
  public let sampleRate: Int
  /// One or two, as in the clips.
  public let channels: Int
  /// Length of the whole program in frames.
  public let frameCount: Int
  /// First frame of each clip, including its incoming overlap.
  public let offsets: [Int]

  /// Preload two to 32 clips of equal sample rate and channel count.
  /// A nonzero crossfade is a linear overlap in seconds, up to five.
  @concurrent public static func prepare(_ clips: [Clip], crossfade: TimeInterval = 0)
    async throws -> Self
  {
    guard (2...32).contains(clips.count), (0...5).contains(crossfade) else {
      throw XVPError.invalidSource
    }
    let inputs = SequenceInputs()
    var intervals = [XVPAudioInterval]()
    var total = 0
    for clip in clips {
      try Task.checkCancellation()
      let url = clip.url
      guard url.isFileURL, (url.host ?? "").isEmpty,
        try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
      else { throw XVPError.invalidSource }
      let file = try AVAudioFile(
        forReading: url, commonFormat: .pcmFormatFloat32, interleaved: false)
      let format = file.processingFormat
      let codec = file.fileFormat.streamDescription.pointee.mFormatID
      guard
        codec == kAudioFormatLinearPCM || codec == kAudioFormatFLAC
          || codec == kAudioFormatAppleLossless,
        (8000...96000).contains(format.sampleRate),
        format.sampleRate.rounded() == format.sampleRate,
        (1...2).contains(format.channelCount), file.length > 0
      else { throw XVPError.invalidSource }
      if let first = inputs.files.first?.processingFormat {
        guard first.channelCount == format.channelCount, first.sampleRate == format.sampleRate
        else {
          throw XVPError.invalidSource
        }
      }
      let range = clip.frames ?? 0..<file.length
      guard range.lowerBound >= 0, range.upperBound <= file.length, !range.isEmpty,
        let count = UInt32(exactly: range.upperBound - range.lowerBound)
      else { throw XVPError.invalidSource }
      if range.lowerBound != 0 { file.framePosition = range.lowerBound }
      guard file.framePosition == range.lowerBound else { throw XVPError.invalidSource }
      total += Int(count)
      inputs.files.append(file)
      intervals.append(XVPAudioInterval(frames: count, offset: 0))
    }
    let format = inputs.files[0].processingFormat
    let channels = Int(format.channelCount)
    let rate = Int(format.sampleRate)
    let capacity = min(32 * 1024 * 1024, 56 + total * channels * 4)
    var data = Data(count: capacity)
    let size = withExtendedLifetime(inputs) {
      data.withUnsafeMutableBytes { raw in
        xvp_apple_v1_audio_sequence(
          UInt32(rate), format.channelCount, crossfade, &intervals,
          UInt(clips.count), raw.bindMemory(to: UInt8.self).baseAddress, UInt(capacity),
          Unmanaged.passUnretained(inputs).toOpaque(),
          { context, index, count, left, right in
            guard let context, let left, let right, !Task.isCancelled else { return 0 }
            let reader = Unmanaged<SequenceInputs>.fromOpaque(context).takeUnretainedValue()
            let file = reader.files[Int(index)]
            if reader.current != index || (reader.block?.frameCapacity ?? 0) < count {
              reader.block = AVAudioPCMBuffer(
                pcmFormat: file.processingFormat, frameCapacity: count)
              reader.current = index
            }
            guard let buffer = reader.block else { return 0 }
            do { try file.read(into: buffer, frameCount: count) } catch { return 0 }
            guard buffer.frameLength == count, let planes = buffer.floatChannelData else {
              return 0
            }
            left.update(from: planes[0], count: Int(count))
            if buffer.format.channelCount == 2 { right.update(from: planes[1], count: Int(count)) }
            return count
          })
      }
    }
    try Task.checkCancellation()
    guard size > 56, size <= capacity else { throw XVPError.invalidSource }
    data.count = Int(size)
    return Self(
      source: XVPByteSource(data: data), sampleRate: rate, channels: channels,
      frameCount: (data.count - 56) / (channels * 4), offsets: intervals.map { Int($0.offset) })
  }
}

// Only borrowed by the synchronous decoder callback on the preparing task.
private final class SequenceInputs {
  var files: [AVAudioFile] = []
  var current: UInt32?
  var block: AVAudioPCMBuffer?
}
