import AVFoundation
import Synchronization

/// Whether a display shows high dynamic range.
///
/// The system looks at its displays anew for every question. That takes up to a tenth of a second
/// at first and half a frame later on, so the answer stays until the system reports a change, and
/// the main actor never asks.
enum HighDynamicRange {
  private static let answer = Mutex<Bool?>(nil)
  /// A change can come while there is no player to hear of it.
  private static let watch: Void = {
    _ = NotificationCenter.default.addObserver(
      forName: AVPlayer.eligibleForHDRPlaybackDidChangeNotification, object: nil, queue: nil
    ) { _ in answer.withLock { $0 = nil } }
  }()

  /// Whoever comes while the system thinks about it waits for the answer.
  static var isShown: Bool {
    watch
    return answer.withLock { answer in
      let isShown = answer ?? AVPlayer.eligibleForHDRPlayback
      answer = isShown
      return isShown
    }
  }

  /// Ask again after a change.
  static func look() -> Bool {
    answer.withLock { $0 = nil }
    return isShown
  }
}
