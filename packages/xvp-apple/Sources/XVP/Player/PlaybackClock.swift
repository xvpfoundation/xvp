import Foundation
import Observation

/// The position of a player, for views that show it.
///
/// It changes several times a second. A view that only reads other properties of the
/// player is not drawn again for it.
@MainActor @Observable
public final class PlaybackClock {
  /// Seconds on the timeline of the source.
  public internal(set) var time: TimeInterval = 0

  init() {}
}
