import Dispatch
import Network
import XVPBridge

/// One monitor per scheduled network retry. A path change cannot interrupt
/// healthy playback or independently start another request.
@MainActor
final class PathRetry {
  private let monitor = NWPathMonitor()
  private let start = DispatchTime.now()
  private let backoff: UInt32
  private var completion: (() -> Void)?
  private var timer: Task<Void, Never>?
  private var unavailable = false

  #if DEBUG
    // Override just the path signal while exercising the actual timers,
    // transport and decoder. nil restores the most recent system path.
    var testUnavailable: Bool? { didSet { schedule() } }
    private(set) var receivedPath = false
  #endif

  init(delay: UInt32, retry: @escaping () -> Void) {
    backoff = delay
    completion = retry
    monitor.pathUpdateHandler = { [weak self] path in
      let down = path.status == .unsatisfied
      MainActor.assumeIsolated {
        guard let self, self.completion != nil else { return }
        #if DEBUG
          self.receivedPath = true
        #endif
        if self.unavailable != down {
          self.unavailable = down
          self.schedule()
        }
      }
    }
    monitor.start(queue: .main)
    schedule()
  }

  private func schedule() {
    guard let completion else { return }
    let elapsed = (DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1_000_000
    var down = unavailable
    #if DEBUG
      down = testUnavailable ?? down
    #endif
    let remaining = xvp_apple_v1_handoff_wait(backoff, elapsed, down ? 1 : 0)
    guard remaining > 0 else {
      cancel()
      completion()
      return
    }
    timer?.cancel()
    timer = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(remaining)) } catch { return }
      guard !Task.isCancelled else { return }
      self?.schedule()
    }
  }

  func cancel() {
    completion = nil
    timer?.cancel()
    timer = nil
    monitor.cancel()
  }
}
