#if !os(tvOS)
  import Foundation
  import Synchronization

  /// What a task of the system is for. The system keeps this text with the task, so the next
  /// process still knows it.
  struct Ticket: Codable, Sendable {
    let folder: UUID
    let name: String
    let isFile: Bool
    let range: ClosedRange<UInt64>?
    /// The networks that it may use, which nobody can change later.
    let allowsExpensive: Bool

    init(_ errand: Errand, in folder: UUID, allowsExpensive: Bool) {
      self.folder = folder
      self.allowsExpensive = allowsExpensive
      name = errand.name
      isFile = errand.isFile
      range = errand.fetch.range
    }

    /// Nil for a task that is not for a download.
    init?(_ task: URLSessionTask) {
      guard let text = task.taskDescription,
        let ticket = try? JSONDecoder().decode(Self.self, from: Data(text.utf8))
      else { return nil }
      self = ticket
    }

    var text: String {
      (try? JSONEncoder().encode(self)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }
  }

  /// Who has the background session with an identifier. The system ends a second one together
  /// with the first, so that has to be gone before the next one begins.
  enum SessionLine {
    private struct Place {
      let queue: DispatchQueue
      let begin: @Sendable () -> Void
    }

    /// The first one has the session.
    private static let lines = Mutex<[String: [Place]]>([:])

    /// Begin on this queue once everybody before has left.
    static func enter(
      _ identifier: String, on queue: DispatchQueue, _ begin: @escaping @Sendable () -> Void
    ) {
      let isFirst = lines.withLock { lines in
        lines[identifier, default: []].append(Place(queue: queue, begin: begin))
        return lines[identifier]?.count == 1
      }
      if isFirst { queue.async(execute: begin) }
    }

    static func leave(_ identifier: String) {
      let next = lines.withLock { lines in
        lines[identifier]?.removeFirst()
        return lines[identifier]?.first
      }
      if let next { next.queue.async(execute: next.begin) }
    }

    /// Come back once the last one has written down everything that it was told.
    static func settle(_ identifier: String) {
      lines.withLock { $0[identifier]?.last?.queue }?.sync {}
    }
  }

  /// What the system says about its tasks.
  enum SessionEvent: Sendable {
    case wrote(URLSessionTask, Int64)
    /// The file is gone once this is handled.
    case loaded(URLSessionTask, URL)
    case completed(URLSessionTask, (any Error)?)
    /// A process that was started for its downloads knows everything now.
    case delivered
  }

  /// Passes on what a session says, on the queue of the session.
  final class SessionListener: NSObject, URLSessionDownloadDelegate {
    private let report: @Sendable (SessionEvent) -> Void

    init(_ report: @escaping @Sendable (SessionEvent) -> Void) { self.report = report }

    func urlSession(
      _ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData written: Int64,
      totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64
    ) { report(.wrote(downloadTask, totalBytesWritten)) }

    func urlSession(
      _ session: URLSession, downloadTask: URLSessionDownloadTask,
      didFinishDownloadingTo location: URL
    ) { report(.loaded(downloadTask, location)) }

    func urlSession(
      _ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?
    ) { report(.completed(task, error)) }

    func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
      report(.delivered)
    }

    func urlSession(_ session: URLSession, didBecomeInvalidWithError error: (any Error)?) {
      if let identifier = session.configuration.identifier { SessionLine.leave(identifier) }
    }
  }
#endif
