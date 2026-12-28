import Foundation
import Synchronization
import XVPBridge

/// Downloads over HTTP.
///
/// All players share the connections, so the next item of a queue starts without another
/// handshake.
struct WebTransport: Sendable {
  /// Changes a request before it is sent, for example to sign it.
  typealias Prepare = @Sendable (URLRequest, Fetch.Reason) async throws -> URLRequest

  /// Sent to the server of the source and to no other.
  var headers: [String: String] = [:]
  var origin: Origin?
  var prepare: Prepare?

  static let session: URLSession = {
    let configuration = URLSessionConfiguration.default
    // Rust keeps the media that it needs, and says how long to wait.
    configuration.urlCache = nil
    configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
    configuration.waitsForConnectivity = false
    configuration.httpMaximumConnectionsPerHost = 8
    return URLSession(configuration: configuration)
  }()

  func start(
    _ fetch: Fetch, at url: URL, report: @escaping @Sendable (Progressed) -> Void
  ) -> any Download {
    let request = request(fetch, at: url)
    let download = WebDownload(
      private: Origin(url) == origin ? Array(headers.keys) : [], origin: origin,
      unprepared: request, report: report)
    guard let prepare else {
      download.send(request, priority: fetch.reason.priority)
      return download
    }
    let task = Task.detached(priority: .userInitiated) {
      do {
        download.send(try await prepare(request, fetch.reason), priority: fetch.reason.priority)
      } catch is CancellationError {
        report(.broke(.lost))
      } catch {
        // The error of the application can hold a secret, so it stays out.
        report(.broke(.refused, "The prepareRequest of the source failed."))
      }
    }
    download.whenCancelled { task.cancel() }
    return download
  }

  func request(_ fetch: Fetch, at url: URL) -> URLRequest {
    var request = URLRequest(url: url)
    if fetch.isHeaderOnly { request.httpMethod = "HEAD" }
    if let range = fetch.range {
      request.setValue(
        "bytes=\(range.lowerBound)-\(range.upperBound)", forHTTPHeaderField: "Range")
    }
    if fetch.isFresh { request.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData }
    // This counts the silence between two packets, which is what patience means.
    request.timeoutInterval = fetch.patience.map { max($0 / .seconds(1), 0.1) } ?? 60
    switch fetch.reason {
    case .media, .preview:
      // A compressed answer would not have the length and the parts that Rust counts on.
      request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
      request.networkServiceType = fetch.reason == .media ? .avStreaming : .default
    case .manifest, .key, .text, .service: request.networkServiceType = .responsiveData
    }
    for (name, value) in fetch.headers { request.setValue(value, forHTTPHeaderField: name) }
    if fetch.isAnonymous {
      request.httpShouldHandleCookies = false
    } else if Origin(url) == origin {
      for (name, value) in headers { request.setValue(value, forHTTPHeaderField: name) }
    }
    return request
  }
}

extension Fetch.Reason {
  fileprivate var priority: Float {
    switch self {
    case .manifest, .key: URLSessionTask.highPriority
    case .media, .text, .service: URLSessionTask.defaultPriority
    case .preview: URLSessionTask.lowPriority
    }
  }
}

/// A server as browsers tell them apart.
struct Origin: Hashable, Sendable {
  private let scheme, host: String
  private let port: Int

  init?(_ url: URL) {
    guard let scheme = url.scheme?.lowercased(), let host = url.host()?.lowercased() else {
      return nil
    }
    self.scheme = scheme
    self.host = host
    port = url.port ?? (scheme == "https" ? 443 : 80)
  }

  /// Whether a server may send requests on to another. Whoever listens to a connection
  /// without encryption learns the address, which can hold a secret.
  func mayLead(to other: Self) -> Bool {
    other.scheme == "https" || (other.scheme == "http" && scheme == "http")
  }
}

/// One request. The session holds on to it until the request is over.
private final class WebDownload: NSObject, Download, URLSessionDataDelegate {
  private struct State {
    var task: URLSessionTask?
    var stop: (@Sendable () -> Void)?
    var isCancelled = false
  }
  private let state = Mutex(State())
  private let ownHeaders: [String]
  private let origin: Origin?
  /// The request before the application changed it.
  private let unprepared: URLRequest
  private let report: @Sendable (Progressed) -> Void

  init(
    private headers: [String], origin: Origin?, unprepared: URLRequest,
    report: @escaping @Sendable (Progressed) -> Void
  ) {
    ownHeaders = headers
    self.origin = origin
    self.unprepared = unprepared
    self.report = report
  }

  func send(_ request: URLRequest, priority: Float) {
    let task = WebTransport.session.dataTask(with: request)
    task.delegate = self
    task.priority = priority
    let isCancelled = state.withLock { state in
      state.task = task
      return state.isCancelled
    }
    if isCancelled { task.cancel() } else { task.resume() }
  }

  func whenCancelled(_ stop: @escaping @Sendable () -> Void) {
    let isCancelled = state.withLock { state in
      state.stop = stop
      return state.isCancelled
    }
    if isCancelled { stop() }
  }

  func cancel() {
    let (task, stop) = state.withLock { state in
      state.isCancelled = true
      return (state.task, state.stop)
    }
    task?.cancel()
    stop?()
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest
  ) async -> URLRequest? {
    guard let from = response.url.flatMap(Origin.init), let to = request.url.flatMap(Origin.init),
      from.mayLead(to: to)
    else { return nil }
    var request = request
    // Headers of the application can hold a secret for the server that it chose.
    if let sent = task.originalRequest, to != sent.url.flatMap(Origin.init) {
      for (name, value) in sent.allHTTPHeaderFields ?? [:] {
        let usual = unprepared.value(forHTTPHeaderField: name)
        if value != usual { request.setValue(usual, forHTTPHeaderField: name) }
      }
    }
    if to != origin {
      for name in ownHeaders { request.setValue(nil, forHTTPHeaderField: name) }
    }
    return request
  }

  func urlSession(
    _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse
  ) async -> URLSession.ResponseDisposition {
    guard let response = response as? HTTPURLResponse else {
      report(.broke(.refused))
      return .cancel
    }
    report(.responded(Answer(response)))
    return .allow
  }

  func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
    report(.received(data))
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?
  ) {
    report(error.map(Progressed.init(brokenBy:)) ?? .finished)
  }
}

extension Progressed {
  /// Say what was wrong with a request that is refused, unless it was the address.
  init(brokenBy error: any Error) {
    let text: String? =
      switch (error as? URLError)?.code {
      case .serverCertificateUntrusted, .serverCertificateHasBadDate,
        .serverCertificateNotYetValid, .serverCertificateHasUnknownRoot:
        "The certificate of the server is not valid."
      case .userAuthenticationRequired, .clientCertificateRejected, .clientCertificateRequired:
        "The server needs a login or a certificate of the client."
      case .appTransportSecurityRequiresSecureConnection:
        "The system blocks http without encryption in this application."
      default: nil
      }
    self = .broke(XVPCause(error), text)
  }
}

extension XVPCause {
  /// Why a request did not come to its end.
  init(_ error: any Error) {
    self =
      switch error {
      case let error as URLError where error.code == .timedOut: .timeout
      case let error as URLError where Self.refusals.contains(error.code): .refused
      default: .lost
      }
  }

  /// Another attempt would end the same way.
  private static let refusals: Set<URLError.Code> = [
    .badURL, .unsupportedURL, .httpTooManyRedirects, .redirectToNonExistentLocation,
    .appTransportSecurityRequiresSecureConnection, .userAuthenticationRequired,
    .serverCertificateUntrusted, .serverCertificateHasBadDate, .serverCertificateNotYetValid,
    .serverCertificateHasUnknownRoot, .clientCertificateRejected, .clientCertificateRequired,
  ]
}

extension Answer {
  init(_ response: HTTPURLResponse) {
    func value(_ name: String) -> String { response.value(forHTTPHeaderField: name) ?? "" }
    let encoding = value("Content-Encoding").lowercased()
    // The length counts the bytes on the wire, but an encoded answer arrives decoded.
    let isPlain = encoding.isEmpty || encoding == "identity"
    self.init(
      status: response.statusCode,
      length: isPlain && response.expectedContentLength >= 0 ? response.expectedContentLength : nil,
      wait: Self.wait(value("Retry-After"), since: value("Date")),
      range: value("Content-Range"), version: value("ETag"), date: value("Date"),
      address: response.url?.absoluteString ?? "", station: value("icy-name"),
      interval: UInt32(value("icy-metaint")) ?? 0)
  }

  /// A number of seconds, or a date by the clock of the server.
  static func wait(_ text: String, since date: String) -> Duration? {
    if let seconds = Double(text), seconds.isFinite, seconds >= 0 {
      return .seconds(min(seconds, 86_400))
    }
    guard let until = try? Date(text, strategy: dates) else { return nil }
    let now = (try? Date(date, strategy: dates)) ?? .now
    return .seconds(min(max(until.timeIntervalSince(now), 0), 86_400))
  }

  /// Dates in HTTP, such as `Thu, 24 Dec 2026 04:20:00 GMT`.
  private static let dates = Date.ParseStrategy(
    format: """
      \(weekday: .abbreviated), \(day: .twoDigits) \(month: .abbreviated) \(year: .defaultDigits) \
      \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits)\
      :\(second: .twoDigits) GMT
      """,
    locale: Locale(identifier: "en_US_POSIX"), timeZone: .gmt)
}
