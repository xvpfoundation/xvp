import Foundation
import Testing
import XVP

#if !SWIFT_PACKAGE
  private final class ResourceMarker: NSObject {}
  extension Bundle {
    static var module: Bundle { Bundle(for: ResourceMarker.self) }
  }
#endif

@Suite(.serialized) @MainActor
struct CodecTests {
  func wait(
    _ player: XVPPlayer, timeout: Duration = .seconds(7), until condition: () -> Bool
  ) async throws {
    let end = ContinuousClock.now + timeout
    while !condition() {
      if let error = player.error { throw error }
      guard ContinuousClock.now < end else { throw XVPError.timedOut }
      try await Task.sleep(for: .milliseconds(20))
    }
  }
}
