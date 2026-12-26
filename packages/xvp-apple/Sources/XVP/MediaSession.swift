import Foundation

/// One file that arrives in pieces, as the network hands them over. Both single-file loaders
/// reject redirects, including same-origin redirects.
final class SingleFileRequest: NSObject, URLSessionDataDelegate {
  /// The body. It ends early if the task that reads it is cancelled.
  let pieces: AsyncThrowingStream<Data, any Error>
  private let body: AsyncThrowingStream<Data, any Error>.Continuation
  /// A stream, because the request can fail before anybody waits for its answer.
  private let answers: AsyncThrowingStream<URLResponse, any Error>
  private let answer: AsyncThrowingStream<URLResponse, any Error>.Continuation
  private let task: URLSessionTask

  init(_ request: URLRequest, in session: URLSession) {
    (pieces, body) = AsyncThrowingStream.makeStream()
    (answers, answer) = AsyncThrowingStream.makeStream()
    task = session.dataTask(with: request)
    super.init()
    task.delegate = self
    body.onTermination = { [task] _ in task.cancel() }
  }

  /// Send the request. The answer comes before the body.
  func response() async throws -> URLResponse {
    try await withTaskCancellationHandler {
      task.resume()
      for try await response in answers { return response }
      throw URLError(.cancelled)
    } onCancel: {
      task.cancel()
    }
  }

  func cancel() { task.cancel() }

  func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse
  ) async -> URLSession.ResponseDisposition {
    answer.yield(response)
    return .allow
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    body.yield(data)
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?
  ) {
    answer.finish(throwing: error ?? URLError(.badServerResponse))
    body.finish(throwing: error)
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping @Sendable (URLRequest?) -> Void
  ) {
    completionHandler(nil)
  }
}

/// Fetch small, finite files from one origin using one ephemeral URLSession.
/// A successful fetch creates an independent in-memory source.
public actor XVPMediaSession {
  /// Why a session could not be made, or a file could not be fetched.
  public enum Failure: Error, Equatable {
    /// An address is not allowed, or belongs to another origin than the session. Allowed is HTTPS,
    /// or HTTP on 127.0.0.1, without a user, a password or a fragment.
    case invalidOrigin
    /// The limit is not from 1 byte to 16 MiB.
    case invalidLimit
    /// This session is still fetching another file.
    case busy
    /// Somebody called ``XVPMediaSession/close()``.
    case closed
    /// The answer of the server is not one whole file with the status 200 and without a content
    /// encoding.
    case rejected
    /// The file is larger than the limit.
    case tooLarge
  }

  private struct Origin: Equatable {
    let scheme: String
    let host: String
    let port: UInt16

    init(_ url: URL) throws {
      guard url.baseURL == nil, url.user == nil, url.password == nil, url.fragment == nil,
        let scheme = url.scheme?.lowercased(), let host = url.host?.lowercased(), !host.isEmpty,
        scheme == "https" || (scheme == "http" && host == "127.0.0.1"),
        let port = UInt16(exactly: url.port ?? (scheme == "https" ? 443 : 80)), port != 0
      else { throw Failure.invalidOrigin }
      self.scheme = scheme
      self.host = host
      self.port = port
    }
  }

  private let origin: Origin
  private let reverse: URL?
  private let session: URLSession
  private var closed = false
  private var active = false

  /// A reverse proxy must expose the same paths on a different origin.
  /// No source query is forwarded. Cookies belong to the contacted host.
  public init(origin: URL, sessionCookies: Bool = false, reverseProxy: URL? = nil) throws {
    let source = try Origin(origin)
    guard origin.query == nil, origin.path.isEmpty || origin.path == "/" else {
      throw Failure.invalidOrigin
    }
    if let reverseProxy {
      let proxy = try Origin(reverseProxy)
      guard proxy != source, proxy.scheme == source.scheme,
        reverseProxy.query == nil, reverseProxy.path.isEmpty || reverseProxy.path == "/"
      else { throw Failure.invalidOrigin }
    }
    self.origin = source
    reverse = reverseProxy
    let configuration = URLSessionConfiguration.ephemeral
    configuration.urlCredentialStorage = nil
    configuration.urlCache = nil
    configuration.timeoutIntervalForRequest = 15
    configuration.timeoutIntervalForResource = 120
    configuration.httpShouldSetCookies = sessionCookies
    if !sessionCookies { configuration.httpCookieStorage = nil }
    session = URLSession(configuration: configuration)
  }

  deinit { session.invalidateAndCancel() }

  /// Cancel any active fetch. Create another session for another account.
  public func close() {
    closed = true
    session.invalidateAndCancel()
  }

  /// Fetch at most 16 MiB. One transfer may run per session. Redirects,
  /// partial responses and content encodings other than identity fail.
  public func source(for url: URL, maxBytes: Int = 16 * 1024 * 1024) async throws -> XVPByteSource {
    try await begin(url, maxBytes: maxBytes, renewal: nil)
  }

  /// Fetch a finite file with an expiring query. After one direct 401 or
  /// 403 without Retry-After, ask the host for a replacement URL for the
  /// same origin and encoded path. A reverse proxy cannot use this option.
  /// The provider owns its timeout. Closing the session discards late results.
  public func source(
    for url: URL, maxBytes: Int = 16 * 1024 * 1024,
    renewingURL provider: @escaping @Sendable () async throws -> URL
  ) async throws -> XVPByteSource {
    guard reverse == nil, url.query?.isEmpty == false else { throw Failure.invalidOrigin }
    return try await begin(url, maxBytes: maxBytes, renewal: provider)
  }

  private func begin(
    _ url: URL, maxBytes: Int, renewal: (@Sendable () async throws -> URL)?
  ) async throws -> XVPByteSource {
    guard !closed else { throw Failure.closed }
    guard !active else { throw Failure.busy }
    guard (1...16 * 1024 * 1024).contains(maxBytes) else { throw Failure.invalidLimit }
    guard try Origin(url) == origin else { throw Failure.invalidOrigin }
    try Task.checkCancellation()
    active = true
    defer { active = false }
    let target: URL
    if let reverse {
      guard url.query == nil,
        let path = URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath,
        var components = URLComponents(url: reverse, resolvingAgainstBaseURL: false)
      else { throw Failure.invalidOrigin }
      components.percentEncodedPath = path
      guard let routed = components.url, try Origin(routed) == Origin(reverse) else {
        throw Failure.invalidOrigin
      }
      target = routed
    } else {
      target = url
    }
    return try await fetch(target, maxBytes: maxBytes, renewal: renewal)
  }

  private func fetch(
    _ target: URL, maxBytes: Int, renewal: (@Sendable () async throws -> URL)?
  ) async throws -> XVPByteSource {
    var request = URLRequest(url: target)
    request.mainDocumentURL = target
    request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
    let file = SingleFileRequest(request, in: session)
    defer { file.cancel() }
    guard let http = try await file.response() as? HTTPURLResponse else { throw Failure.rejected }
    if let renewal, http.statusCode == 401 || http.statusCode == 403,
      http.value(forHTTPHeaderField: "Retry-After") == nil
    {
      file.cancel()
      try Task.checkCancellation()
      guard !closed else { throw Failure.closed }
      let next = try await renewal()
      try Task.checkCancellation()
      guard !closed else { throw Failure.closed }
      guard try Origin(next) == origin,
        next.path(percentEncoded: true) == target.path(percentEncoded: true),
        next.query?.isEmpty == false, next.query != target.query
      else { throw Failure.invalidOrigin }
      return try await fetch(next, maxBytes: maxBytes, renewal: nil)
    }
    guard http.statusCode == 200,
      http.value(forHTTPHeaderField: "Content-Range") == nil,
      (http.value(forHTTPHeaderField: "Content-Encoding") ?? "identity").lowercased()
        == "identity"
    else { throw Failure.rejected }
    let expected = http.expectedContentLength
    guard expected <= maxBytes else { throw Failure.tooLarge }
    var data = Data()
    if expected > 0 { data.reserveCapacity(Int(expected)) }
    for try await piece in file.pieces {
      guard !closed else { throw Failure.closed }
      guard data.count + piece.count <= maxBytes else { throw Failure.tooLarge }
      data.append(piece)
    }
    try Task.checkCancellation()
    guard !closed else { throw Failure.closed }
    guard !data.isEmpty, expected < 0 || data.count == expected else { throw Failure.rejected }
    return XVPByteSource(data: data)
  }
}
