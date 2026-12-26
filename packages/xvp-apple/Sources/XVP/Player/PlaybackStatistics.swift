import CoreMedia
import Foundation
import VideoToolbox

/// What playing took so far, for an application that measures quality.
public struct PlaybackStatistics: Sendable, Equatable {
  /// What turns the media into pictures.
  public enum VideoDecoder: Sendable {
    /// A part of the chip that is made for it.
    case hardware
    /// The processor, which needs more energy.
    case software
  }

  /// From the wish to play until the picture moved or the sound began. Nil if it did not play
  /// yet.
  public internal(set) var startDelay: Duration?
  /// For how long it has played. Pauses and all waiting are left out.
  public internal(set) var played: Duration = .zero
  /// How often it tried to connect again.
  public internal(set) var reconnects = 0
  /// Seconds of media that are ready after the position.
  public internal(set) var bufferedAhead: TimeInterval = 0
  /// Bits per second that the network carried lately.
  public internal(set) var networkSpeed: Double?
  /// Bytes that came from the network or the disk.
  public internal(set) var bytesReceived: UInt64 = 0
  /// Bytes of media that are kept in memory.
  public internal(set) var bytesInMemory: UInt64 = 0
  /// How often playback ran dry.
  public internal(set) var stalls = 0
  /// How long the viewer waited for that.
  public internal(set) var stalledTime: Duration = .zero
  /// Pictures that were decoded.
  public internal(set) var frames = 0
  /// Those among ``frames`` that came too late for the screen.
  public internal(set) var droppedFrames = 0
  /// What the system chooses for these pictures. Nil without a picture, and where only the
  /// route knows it: ``PlaybackRoute/reader`` and ``PlaybackRoute/system``.
  public internal(set) var videoDecoder: VideoDecoder?
}

extension PlaybackStatistics.VideoDecoder {
  /// The layer does not tell what it uses, so this asks for a decoder of its own.
  @concurrent init?(of format: CMFormatDescription) async {
    var session: VTDecompressionSession?
    VTDecompressionSessionCreate(
      allocator: nil, formatDescription: format, decoderSpecification: nil,
      imageBufferAttributes: nil, outputCallback: nil, decompressionSessionOut: &session)
    guard let session else { return nil }
    defer { VTDecompressionSessionInvalidate(session) }
    var answer: Unmanaged<CFTypeRef>?
    // Decoders in software do not know the question.
    _ = withUnsafeMutablePointer(to: &answer) {
      VTSessionCopyProperty(
        session, key: kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder,
        allocator: nil, valueOut: $0)
    }
    self = answer?.takeRetainedValue() as? Bool == true ? .hardware : .software
  }
}
