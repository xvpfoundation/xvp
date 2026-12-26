import Foundation

/// Tasks that wait for the same thing to happen.
@MainActor final class Gate {
  typealias Outcome = Result<Void, PlaybackError>
  private var waiting: [UUID: CheckedContinuation<Outcome, Never>] = [:]

  /// Returns once somebody opens the gate. A cancelled task stops waiting at once.
  func wait() async throws(PlaybackError) {
    let id = UUID()
    let outcome = await withTaskCancellationHandler {
      await withCheckedContinuation { (continuation: CheckedContinuation<Outcome, Never>) in
        if Task.isCancelled {
          continuation.resume(returning: .failure(.cancelled))
        } else {
          waiting[id] = continuation
        }
      }
    } onCancel: {
      Task { @MainActor in self.resume(id) }
    }
    try outcome.get()
  }

  private func resume(_ id: UUID) {
    waiting.removeValue(forKey: id)?.resume(returning: .failure(.cancelled))
  }

  /// Let everybody through who waits now.
  func open(_ outcome: Outcome = .success(())) {
    let everyone = waiting.values
    waiting.removeAll()
    for continuation in everyone { continuation.resume(returning: outcome) }
  }
}
