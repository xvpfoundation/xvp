import Foundation
import Synchronization
import XVPBridge

/// Lets the application change the requests that the reader sends. The thread that sends one
/// waits for the answer.
final class ReaderPreparation: Sendable {
  /// A request as both sides write it.
  private struct Message: Codable {
    enum Purpose: String, Codable { case manifest, media }
    var url: URL
    var headers: [String: String]
    var purpose: Purpose?
  }
  private final class Answer: Sendable {
    let request = Mutex<URLRequest?>(nil)
    let isThere = DispatchSemaphore(value: 0)
  }
  private let prepare: RequestPreparation
  private let isCancelled = Atomic(false)

  init(_ prepare: @escaping RequestPreparation) { self.prepare = prepare }

  /// Let go of a thread that waits, even if the application never answers.
  func cancel() { isCancelled.store(true, ordering: .relaxed) }

  /// For Rust, which keeps this until it has sent its last request.
  var shared: XVPPreparation {
    XVPPreparation(
      context: Unmanaged.passRetained(self).toOpaque(),
      prepare: { context, request, bytes, capacity in
        guard let context, let request, let bytes else { return -1 }
        let preparation = Unmanaged<ReaderPreparation>.fromOpaque(context).takeUnretainedValue()
        guard let answer = preparation.change(Data(String(cString: request).utf8)),
          answer.count <= Int(capacity)
        else { return -1 }
        answer.copyBytes(to: bytes, count: answer.count)
        return Int32(answer.count)
      },
      release: { context in
        if let context { Unmanaged<ReaderPreparation>.fromOpaque(context).release() }
      })
  }

  private func change(_ question: Data) -> Data? {
    guard let message = try? JSONDecoder().decode(Message.self, from: question) else { return nil }
    var request = URLRequest(url: message.url)
    for (name, value) in message.headers { request.setValue(value, forHTTPHeaderField: name) }
    let purpose: RequestPurpose = message.purpose == .manifest ? .manifest : .media
    guard let changed = wait(for: request, purpose), let url = changed.url else { return nil }
    return try? JSONEncoder().encode(
      Message(url: url, headers: changed.allHTTPHeaderFields ?? [:]))
  }

  private func wait(for request: URLRequest, _ purpose: RequestPurpose) -> URLRequest? {
    let answer = Answer()
    let task = Task.detached(priority: .userInitiated) { [prepare] in
      let changed = try? await prepare(request, purpose)
      answer.request.withLock { $0 = changed }
      answer.isThere.signal()
    }
    while answer.isThere.wait(timeout: .now() + .milliseconds(25)) == .timedOut {
      guard !isCancelled.load(ordering: .relaxed) else {
        task.cancel()
        return nil
      }
    }
    return answer.request.withLock { $0 }
  }
}
