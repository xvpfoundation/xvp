import Foundation

/// Something that happened, for an application that acts on it or writes it down.
///
/// More can follow in a later version, so a `switch` needs a `default`.
public enum PlaybackEvent: Sendable, Equatable {
  /// ``Player/status`` has another value now.
  case statusChanged(PlaybackStatus)
  /// The player went to another position, in seconds, with a seek or a step.
  case seeked(to: TimeInterval)
  /// Another track plays, because somebody chose it or because the quality follows the
  /// network. Nil if there is none, as for subtitles that are off.
  case trackChanged(MediaTrack?, of: MediaTrack.Kind)
  /// Nobody can read the file of these subtitles, so they are off. Choosing them once more
  /// tries again.
  case subtitlesFailed(MediaTrack, PlaybackError)
  /// The ``PlaybackQueue`` of the player went to another item. Nil if the one that played was
  /// removed.
  case itemChanged(PlaybackQueue.Item.ID?)
  /// The stream says something about a moment, usually some time ahead of it. It says it again
  /// after a seek.
  case metadata(TimedMetadata)
  /// Playback came to the beginning of one of ``Player/dateRanges``. Going to a position
  /// behind it says nothing.
  case dateRangeStarted(DateRange)
  /// An item in a break of the stream begins, such as an ad.
  case interstitialStarted(Interstitial)
  /// It is over. With `endsBreak`, the stream goes on now. Otherwise the next item follows.
  case interstitialEnded(Interstitial, endsBreak: Bool)
}

/// A stretch that an HLS stream marks with `EXT-X-DATERANGE`, such as a program or an ad.
public struct DateRange: Identifiable, Sendable, Equatable {
  /// The `ID` in the playlist.
  public let id: String
  /// Seconds on the timeline of the source.
  public let start: TimeInterval
  /// Nil until the stream says.
  public let end: TimeInterval?
  /// The `CLASS`, which tells what the attributes mean. It can be empty.
  public let kind: String
  /// All that the playlist says, by the names there, such as `SCTE35-OUT` or `X-TITLE`.
  public let attributes: [String: String]
}
