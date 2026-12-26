import Foundation
import Observation

/// A short word about what just changed, such as the volume.
nonisolated struct Notice: Equatable {
  var symbol: String
  var text: String
  /// A share from 0 to 1 that is shown as a bar.
  var level: Double?
}

/// Shows one notice at a time. A new one takes the place of the last.
@Observable final class Notices {
  private(set) var current: Notice?
  @ObservationIgnored private var leaving: Task<Void, Never>?

  func show(
    _ symbol: String, _ text: String, level: Double? = nil, for time: Duration = .seconds(1)
  ) {
    current = Notice(symbol: symbol, text: text, level: level)
    leaving?.cancel()
    leaving = Task {
      try? await Task.sleep(for: time)
      if !Task.isCancelled { current = nil }
    }
  }

  func clear() {
    leaving?.cancel()
    current = nil
  }
}
