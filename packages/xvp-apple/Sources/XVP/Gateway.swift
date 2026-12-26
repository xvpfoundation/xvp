import Foundation

/// A host catalog key. The gateway receives no arbitrary stream URL.
public struct XVPGatewayFeed: Sendable, Equatable {
  /// How the feed reaches the gateway. The player itself only gets the output of the gateway.
  public enum Transport: String, Sendable {
    /// The Real-Time Streaming Protocol.
    case rtsp
    /// The Real-time Transport Protocol.
    case rtp
    /// UDP packets to a multicast group.
    case udpMulticast = "udp-multicast"
    /// Secure Reliable Transport.
    case srt
    /// Reliable Internet Stream Transport.
    case rist
    #if os(tvOS)
      /// The host terminates the peer connection and provides live MPEG-TS.
      case webRTC = "webrtc"
    #endif
  }

  /// Name of the feed in the catalog: up to 128 letters, digits, hyphens and underscores.
  public let id: String
  /// How the feed reaches the gateway.
  public let transport: Transport

  public init(id: String, transport: Transport) throws {
    func alphanumeric(_ c: UInt8) -> Bool {
      (48...57).contains(c) || (65...90).contains(c) || (97...122).contains(c)
    }
    guard let first = id.utf8.first, alphanumeric(first), id.utf8.count <= 128,
      id.utf8.allSatisfy({ alphanumeric($0) || $0 == 45 || $0 == 95 })
    else { throw XVPError.invalidSource }
    self.id = id
    self.transport = transport
  }
}

/// One gateway allocation per resolution. The callback releases that
/// allocation, including when a cancelled resolver returns late.
public struct XVPGatewayOutput: Sendable {
  /// Where the live MPEG-TS stream is. It has to end in `.ts`, without a query, and use HTTPS, or
  /// HTTP on 127.0.0.1.
  public let url: URL
  fileprivate let release: @Sendable () -> Void

  public init(url: URL, release: @escaping @Sendable () -> Void = {}) {
    self.url = url
    self.release = release
  }
}

// Resolution may outlive its caller if a host ignores cancellation.
// Keep the continuation separate from the resolver task and the player.
@MainActor final class GatewayRequest {
  private var pending: CheckedContinuation<XVPGatewayOutput, Error>?
  private var resolver: Task<Void, Never>?
  private var deadline: Task<Void, Never>?

  func resolve(
    _ feed: XVPGatewayFeed, timeout: Duration,
    using host: @escaping @Sendable (XVPGatewayFeed) async throws -> XVPGatewayOutput
  ) async throws -> XVPGatewayOutput {
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        pending = continuation
        resolver = Task { [weak self] in
          guard !Task.isCancelled else { return }
          do {
            let output = try await host(feed)
            guard let self, self.pending != nil else {
              output.release()
              return
            }
            self.finish(.success(output))
          } catch {
            self?.finish(.failure(XVPError.invalidSource))
          }
        }
        deadline = Task { [weak self] in
          do { try await Task.sleep(for: timeout) } catch { return }
          self?.finish(.failure(XVPError.timedOut))
        }
      }
    } onCancel: {
      Task { @MainActor in self.cancel() }
    }
  }

  func cancel() { finish(.failure(CancellationError())) }

  private func finish(_ result: Result<XVPGatewayOutput, Error>) {
    guard let pending else { return }
    self.pending = nil
    deadline?.cancel()
    resolver?.cancel()
    pending.resume(with: result)
  }
}

extension XVPPlayer {
  /// Ask the host for an approved live MPEG-TS endpoint. Resolving a
  /// catalog entry does not interrupt the current player until accepted.
  /// Only the gateway handles the upstream contribution transport.
  public func openGateway(
    _ feed: XVPGatewayFeed, autoplay: Bool = false, timeout: Duration = .seconds(10),
    using host: @escaping @Sendable (XVPGatewayFeed) async throws -> XVPGatewayOutput
  ) async throws {
    try Task.checkCancellation()
    guard timeout > .zero && timeout <= .seconds(60) else { throw XVPError.invalidSource }
    gatewayRequest?.cancel()
    let request = GatewayRequest()
    gatewayRequest = request
    defer { if gatewayRequest === request { gatewayRequest = nil } }
    let output = try await request.resolve(feed, timeout: timeout, using: host)
    var attached = false
    defer { if !attached { output.release() } }
    try Task.checkCancellation()
    guard gatewayRequest === request else { throw CancellationError() }
    let url = output.url
    guard url.pathExtension.lowercased() == "ts", url.baseURL == nil,
      url.scheme?.lowercased() == "https"
        || (url.scheme?.lowercased() == "http" && url.host == "127.0.0.1"),
      url.query == nil && url.fragment == nil && url.user == nil && url.password == nil
    else { throw XVPError.invalidSource }
    var options = XVPOptions()
    options.mode = .live
    // Reuse the Rust exact-endpoint policy for public broadcasts. This
    // session has no backups and must never follow an HTTP redirect.
    options.alternateSources = true
    try await begin(.url(url), autoplay: autoplay, decoding: .software, options: options) {
      gatewayOutput = output
      attached = true
    }
  }

  func releaseGateway() {
    let output = gatewayOutput
    gatewayOutput = nil
    output?.release()
  }
}
