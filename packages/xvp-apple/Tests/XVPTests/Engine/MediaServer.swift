import Foundation
import Network
import Synchronization

/// A small HTTP server on this machine that does what a test tells it to.
final class MediaServer: Sendable {
  struct Request: Sendable {
    let method, path: String
    /// Names are in lower case.
    let headers: [String: String]

    var range: ClosedRange<Int>? {
      guard let value = headers["range"], value.hasPrefix("bytes=") else { return nil }
      let ends = value.dropFirst(6).split(separator: "-", omittingEmptySubsequences: false)
      guard ends.count == 2, let first = Int(ends[0]) else { return nil }
      return first...(Int(ends[1]) ?? .max / 2)
    }
  }

  struct Response: Sendable {
    var status = 200
    var headers: [String: String] = [:]
    var body = Data()
    /// Wait this long before the first byte.
    var delay: Duration = .zero
    /// Close the connection after this many bytes of the body.
    var cut: Int?
    /// Bytes per second. Nil for as fast as it goes.
    var speed: Int?

    static func status(_ status: Int, headers: [String: String] = [:]) -> Self {
      Self(status: status, headers: headers)
    }

    /// Answer the way a file server does, with parts and a version.
    static func file(_ data: Data, for request: Request, type: String = "video/mp4") -> Self {
      var response = Self(headers: ["Content-Type": type, "ETag": "\"\(data.count)\""])
      response.headers["Accept-Ranges"] = "bytes"
      guard let range = request.range else {
        response.body = data
        return response
      }
      guard range.lowerBound < data.count else {
        response.status = 416
        response.headers["Content-Range"] = "bytes */\(data.count)"
        return response
      }
      let last = min(range.upperBound, data.count - 1)
      response.status = 206
      response.headers["Content-Range"] = "bytes \(range.lowerBound)-\(last)/\(data.count)"
      response.body = data.dropFirst(range.lowerBound).prefix(last - range.lowerBound + 1)
      return response
    }
  }

  typealias Handler = @Sendable (Request) async -> Response

  let url: URL
  private let listener: NWListener
  private let log = Mutex<[Request]>([])

  /// Every request so far.
  var requests: [Request] { log.withLock { $0 } }

  init(_ handler: @escaping Handler) async throws {
    let parameters = NWParameters.tcp
    parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
    let listener = try NWListener(using: parameters)
    self.listener = listener
    let log = Log()
    listener.newConnectionHandler = { connection in
      connection.start(queue: .global())
      Task { await Self.serve(connection, handler, log) }
    }
    let port = await withCheckedContinuation { (ready: CheckedContinuation<UInt16?, Never>) in
      let once = Atomic(false)
      listener.stateUpdateHandler = { state in
        switch state {
        case .ready:
          if !once.exchange(true, ordering: .relaxed) {
            ready.resume(returning: listener.port?.rawValue)
          }
        case .failed, .cancelled:
          if !once.exchange(true, ordering: .relaxed) { ready.resume(returning: nil) }
        default: break
        }
      }
      listener.start(queue: .global())
    }
    guard let port else { throw URLError(.cannotConnectToHost) }
    url = URL(string: "http://127.0.0.1:\(port)")!
    log.record = { [weak self] request in self?.log.withLock { $0.append(request) } }
  }

  deinit { listener.cancel() }

  /// Connects the requests with a server that is not made yet.
  private final class Log: Sendable {
    private let handler = Mutex<(@Sendable (Request) -> Void)?>(nil)
    var record: @Sendable (Request) -> Void {
      get { handler.withLock { $0 } ?? { _ in } }
      set { handler.withLock { $0 = newValue } }
    }
  }

  private static func serve(
    _ connection: NWConnection, _ handler: Handler, _ log: Log
  ) async {
    defer { connection.cancel() }
    var waiting = Data()
    while true {
      while waiting.range(of: Data("\r\n\r\n".utf8)) == nil {
        guard let more = try? await receive(connection) else { return }
        waiting.append(more)
      }
      guard let end = waiting.range(of: Data("\r\n\r\n".utf8)),
        let request = parse(waiting[..<end.lowerBound])
      else { return }
      waiting = Data(waiting[end.upperBound...])
      log.record(request)
      let response = await handler(request)
      if response.delay > .zero { try? await Task.sleep(for: response.delay) }
      guard await send(response, for: request, to: connection) else { return }
    }
  }

  private static func parse(_ data: Data) -> Request? {
    let lines = String(decoding: data, as: UTF8.self).components(separatedBy: "\r\n")
    let words = lines[0].split(separator: " ")
    guard words.count == 3 else { return nil }
    var headers: [String: String] = [:]
    for line in lines.dropFirst() {
      guard let colon = line.firstIndex(of: ":") else { continue }
      headers[line[..<colon].lowercased()] =
        line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
    }
    return Request(method: String(words[0]), path: String(words[1]), headers: headers)
  }

  /// False if the connection ends with this.
  private static func send(
    _ response: Response, for request: Request, to connection: NWConnection
  ) async -> Bool {
    var head = "HTTP/1.1 \(response.status) Test\r\nContent-Length: \(response.body.count)\r\n"
    for (name, value) in response.headers { head += "\(name): \(value)\r\n" }
    var body = request.method == "HEAD" ? Data() : response.body
    if let cut = response.cut { body = body.prefix(cut) }
    guard await send(Data((head + "\r\n").utf8), to: connection) else { return false }
    let part = response.speed.map { max($0 / 50, 1) } ?? 1 << 20
    while !body.isEmpty {
      guard await send(Data(body.prefix(part)), to: connection) else { return false }
      body = body.dropFirst(part)
      if response.speed != nil { try? await Task.sleep(for: .milliseconds(20)) }
    }
    return response.cut == nil
  }

  private static func send(_ data: Data, to connection: NWConnection) async -> Bool {
    await withCheckedContinuation { done in
      connection.send(
        content: data, completion: .contentProcessed { done.resume(returning: $0 == nil) })
    }
  }

  private static func receive(_ connection: NWConnection) async throws -> Data {
    try await withCheckedThrowingContinuation { done in
      connection.receive(minimumIncompleteLength: 1, maximumLength: 65_536) { data, _, _, error in
        if let data, !data.isEmpty {
          done.resume(returning: data)
        } else {
          done.resume(throwing: error ?? NWError.posix(.ECONNRESET))
        }
      }
    }
  }
}
