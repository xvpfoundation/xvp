import AVFoundation

extension XVPRoutePicker {
  /// Why nobody could look for other routes.
  public enum DiscoveryError: Error {
    /// The system turned the search off.
    case unavailable
  }

  /// Check for an alternative route while the user is choosing a device.
  /// No identities or addresses are returned. Do not poll in the background.
  public static func detectAlternatives() async throws -> Bool {
    try await detect(using: AVRouteDetector())
  }

  static func detect(using detector: AVRouteDetector) async throws -> Bool {
    try Task.checkCancellation()
    detector.isRouteDetectionEnabled = true
    defer { detector.isRouteDetectionEnabled = false }
    let end = ContinuousClock.now + .seconds(3)
    while !detector.multipleRoutesDetected && ContinuousClock.now < end {
      guard detector.isRouteDetectionEnabled else { throw DiscoveryError.unavailable }
      try await Task.sleep(for: .milliseconds(100))
    }
    try Task.checkCancellation()
    guard detector.isRouteDetectionEnabled else { throw DiscoveryError.unavailable }
    return detector.multipleRoutesDetected
  }
}

/// One approved URL and one receiver selected by the user. The host
/// authorizes both and owns local playback. The provider must release
/// pending work as well as active playback when disconnected.
@MainActor public final class XVPRemoteSession<Controls: Sendable> {
  /// Why a session could not be made or started.
  public enum Failure: Error {
    /// This device has no support for it, or the receiver did not take the session.
    case unavailable
    /// The address is not HTTPS, or it has a user, a password, a query or a fragment.
    case rejected
    /// The session was started or stopped before. Make a new one.
    case alreadyUsed
  }

  private var connect: (@MainActor () async throws -> Controls)?
  private var disconnect: (@MainActor () -> Void)?

  /// Supply a shareable HTTPS URL and callbacks for one paired receiver.
  /// Disconnect can run before connect, during startup, or after success.
  public init(
    url: URL, connect: @escaping @MainActor (URL) async throws -> Controls,
    disconnect: @escaping @MainActor () -> Void
  ) throws {
    guard url.baseURL == nil, url.scheme?.lowercased() == "https",
      let host = url.host, !host.isEmpty, url.user == nil, url.password == nil,
      url.fragment == nil, url.query == nil, (1...65535).contains(url.port ?? 443)
    else { throw Failure.rejected }
    self.connect = { try await connect(url) }
    self.disconnect = disconnect
  }

  /// Keep this handle while using the returned playback controls.
  public func start() async throws -> Controls {
    guard let connect else { throw Failure.alreadyUsed }
    self.connect = nil
    do {
      try Task.checkCancellation()
      let media = try await withTaskCancellationHandler {
        try await connect()
      } onCancel: { [weak self] in
        Task { @MainActor in self?.stop() }
      }
      try Task.checkCancellation()
      guard disconnect != nil else { throw CancellationError() }
      return media
    } catch {
      stop()
      throw error
    }
  }

  /// Stop on deactivation, source replacement or loss of authorization.
  public func stop() {
    let cleanup = disconnect
    connect = nil
    disconnect = nil
    cleanup?()
  }

  isolated deinit { stop() }
}

#if os(iOS) && canImport(AVSystemRouting) && !targetEnvironment(macCatalyst)
  import AVSystemRouting

  @available(iOS 27, *)
  extension XVPRemoteSession where Controls == AVSystemRouteMediaSession {
    /// Whether the system has an extension that can play on such a receiver.
    public static var isAvailable: Bool {
      AVSystemRouteController.supportedExtensionAvailable
    }

    /// Call from a system activation event after the app approves the
    /// receiver and URL. The receiver fetches the media independently.
    public convenience init(url: URL, on route: AVSystemRoute) throws {
      guard Self.isAvailable else { throw Failure.unavailable }
      var attached: AVSystemRouteSession?
      try self.init(
        url: url,
        connect: { approved in
          let session = AVSystemRouteSession(url: approved, mode: .player)
          guard route.addSession(session) else { throw Failure.unavailable }
          attached = session
          return try await session.start()
        },
        disconnect: {
          if let attached { route.removeSession(attached) }
          attached = nil
        })
    }
  }
#endif
