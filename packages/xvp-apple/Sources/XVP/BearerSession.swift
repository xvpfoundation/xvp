import Foundation
import XVPBridge

/// Scoped to a single player opening. The callback and returned value
/// are never added to public options, reports, events or queue entries.
@MainActor final class BearerSession {
  private var provider: (@Sendable () async throws -> String)?
  private var task: Task<Void, Never>?
  private var replacement: String?

  init(_ provider: @escaping @Sendable () async throws -> String) {
    self.provider = provider
  }

  func configure(_ options: inout XVPOptions) {
    options.renewBearer = provider != nil
    if let replacement {
      options.headers = options.headers.filter { $0.key.lowercased() != "authorization" }
      options.headers["Authorization"] = "Bearer " + replacement
    }
  }

  func respond(to worker: UInt64) {
    guard let provider else {
      _ = xvp_apple_v1_renew_bearer(worker, nil, 0)
      return
    }
    self.provider = nil
    task = Task { [weak self] in
      guard !Task.isCancelled else { return }
      guard let token = try? await provider(), !Task.isCancelled,
        token.utf8.count <= 4096
      else {
        _ = xvp_apple_v1_renew_bearer(worker, nil, 0)
        return
      }
      let accepted = Array(token.utf8).withUnsafeBufferPointer {
        xvp_apple_v1_renew_bearer(worker, $0.baseAddress, UInt($0.count))
      }
      if accepted != 0 { self?.replacement = token }
    }
  }

  func retire() {
    task?.cancel()
    task = nil
  }
}
