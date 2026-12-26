import Foundation
import XVPBridge

/// Source-scoped stereo processing after the reader equalizer. The host
/// supplies measurements for the selected track. No metadata is inferred.
public struct XVPAudioMix: Encodable, Sendable {
  /// A gain for the whole track, from what somebody measured. It raises the sound by 12 dB at most,
  /// and never so far that the peak gets louder than full scale.
  public enum Level: Sendable {
    /// A correction in decibels, and the highest sample of the track, where 1 is full scale.
    case replayGain(db: Double, peak: Double)
    /// The loudness of the track and the loudness that you want, both in LUFS, and the highest
    /// sample of the track, where 1 is full scale.
    case loudness(integratedLUFS: Double, targetLUFS: Double, peak: Double)
  }

  /// Makes loud passages quieter.
  public struct Compression: Sendable {
    let parameters: [Double]
    /// Validated when creating the mix. Threshold −60...0 dBFS, ratio
    /// 1...20 and release 20...2000 ms. No makeup gain or lookahead.
    public init(thresholdDBFS: Double, ratio: Double, releaseMS: Double) {
      parameters = [thresholdDBFS, ratio, releaseMS]
    }
  }

  private let left, right: [Double]
  private let level, compression: [Double]?
  private let dialogueDb: Double

  /// Each output row takes two stereo or six L, R, C, LFE, Ls, Rs weights.
  /// The sum of absolute weights in each row cannot exceed one.
  /// Dialogue enhancement reduces stereo difference by 0...12 dB.
  public init(
    left: [Double] = [1, 0], right: [Double] = [0, 1],
    level: Level? = nil, dialogueDB: Double = 0, compression: Compression? = nil
  ) throws {
    guard left.count == 2 || left.count == 6, left.count == right.count else {
      throw XVPError.invalidSource
    }
    self.left = left
    self.right = right
    self.compression = compression?.parameters
    self.dialogueDb = dialogueDB
    switch level {
    case .none: self.level = nil
    case .replayGain(let db, let peak): self.level = [db, peak]
    case .loudness(let measured, let target, let peak):
      self.level = [target - measured, peak]
    }
    guard let data = try? JSONEncoder().encode(self),
      data.withUnsafeBytes({ bytes in
        xvp_apple_v1_valid_mix(bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count)) != 0
      })
    else { throw XVPError.invalidSource }
  }
}
