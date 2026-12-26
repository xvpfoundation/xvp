#if os(iOS) || os(macOS)
  import WebKit

  /// Receive a single, authenticated host offer with WebKit. Each receiver
  /// has an independent inline surface, peer connection and ICE queue.
  /// The app owns signaling. This route never asks for camera or mic access.
  @MainActor public final class XVPWebRTCReceiver {
    #if os(macOS)
      /// Attach this surface before starting playback. Retain the receiver.
      public let view = NSView()
    #else
      /// Attach this surface before starting playback. Retain the receiver.
      public let view = UIView()
    #endif
    let web: WKWebView
    private var started = false
    private var closed = false
    private var pending: [UUID: CheckedContinuation<String, any Error>] = [:]

    /// What the receiver is doing at one moment.
    public struct Status: Decodable, Sendable {
      /// The `connectionState` of WebRTC, such as `connected`.
      public let connection: String
      /// Whether the video element is paused.
      public let paused: Bool
      /// Whether the video element is silent.
      public let muted: Bool
      /// Whether sound arrives.
      public let audio: Bool
      /// Whether pictures arrive.
      public let video: Bool
      /// Width of the picture in pixels. Zero until there is one.
      public let width: Int
      /// Height of the picture in pixels. Zero until there is one.
      public let height: Int
      /// Position of the video element in seconds.
      public let seconds: Double
    }

    /// Trusted configuration from the host, never from a remote description.
    public struct Server: Sendable, CustomStringConvertible, CustomDebugStringConvertible {
      fileprivate let values: [String: String]
      /// Always the same text, so that no log shows an address or a secret.
      public var description: String { "ICE server" }
      /// Always the same text, so that no log shows an address or a secret.
      public var debugDescription: String { description }
      public init(url: String, username: String = "", credential: String = "") throws {
        guard url.utf8.count <= 1024, username.utf8.count <= 512,
          credential.utf8.count <= 1024,
          !url.contains(where: { $0.isWhitespace || $0 == "@" || $0 == "/" }),
          ["stun:", "turn:", "turns:"].contains(where: {
            url.hasPrefix($0) && url.utf8.count > $0.utf8.count
          })
        else { throw XVPError.invalidSource }
        values = ["urls": url, "username": username, "credential": credential]
      }
    }

    public init() {
      let configuration = WKWebViewConfiguration()
      configuration.websiteDataStore = .nonPersistent()
      #if os(iOS)
        configuration.allowsInlineMediaPlayback = true
        configuration.allowsPictureInPictureMediaPlayback = false
      #endif
      configuration.mediaTypesRequiringUserActionForPlayback = []
      configuration.allowsAirPlayForMediaPlayback = false
      web = WKWebView(frame: .zero, configuration: configuration)
      #if os(macOS)
        web.autoresizingMask = [.width, .height]
        view.wantsLayer = true
        view.layer?.backgroundColor = NSColor.black.cgColor
      #else
        web.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        web.scrollView.isScrollEnabled = false
        web.isUserInteractionEnabled = false
        web.isOpaque = false
        view.backgroundColor = .black
      #endif
      view.addSubview(web)
      // No remote page, subresources, script tags or native message handlers.
      web.loadHTMLString(
        """
        <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; media-src blob:">
        <style>body{margin:0;background:black}video{width:100vw;height:100vh;object-fit:contain}</style>
        <video playsinline muted></video>
        """, baseURL: URL(string: "https://xvp.invalid/"))
    }

    /// One offer per receiver. Forward the answer to the sender before
    /// forwarding candidates. Serialize signaling in the host.
    public func answer(offer: String, servers: [Server] = []) async throws -> String {
      guard !started, !closed, !offer.isEmpty, offer.utf8.count <= 131072, servers.count <= 8
      else { throw XVPError.invalidSource }
      try Task.checkCancellation()
      started = true
      do {
        let deadline = ContinuousClock.now + .seconds(5)
        while web.isLoading {
          guard !closed else { throw CancellationError() }
          guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
          try await Task.sleep(for: .milliseconds(10))
        }
        let answer = try await call(
          Self.connect, ["offer": offer, "servers": servers.map(\.values)])
        guard !answer.isEmpty, answer.utf8.count <= 131072 else { throw XVPError.invalidSource }
        return answer
      } catch {
        close()
        throw error
      }
    }

    /// Ordered, single-use JSON RTCIceCandidateInit messages for signaling.
    public func takeCandidates() async throws -> [String] {
      let json = try await call("return JSON.stringify(window.peer.candidates.splice(0))")
      return try JSONDecoder().decode([String].self, from: Data(json.utf8))
    }

    /// Pass on a candidate of the sender, as the JSON of an `RTCIceCandidateInit`. A receiver takes
    /// up to 128 of them, with up to 4096 bytes each.
    public func addCandidate(_ json: String) async throws {
      guard json.utf8.count <= 4096 else { throw XVPError.invalidSource }
      _ = try await call(
        """
        const state = window.peer, candidate = JSON.parse(message)
        if (!candidate || typeof candidate.candidate !== 'string' || state.received >= 128)
          throw Error()
        state.received++
        await state.connection.addIceCandidate(candidate)
        return 'ok'
        """, ["message": json])
    }

    /// Show what arrives, without sound unless `muted` is false.
    public func play(muted: Bool = true) async throws {
      _ = try await call(
        """
        const v=window.peer.video
        v.muted=muted
        await v.play()
        return 'ok'
        """, ["muted": muted])
    }

    /// Pause the video element. The connection stays.
    public func pause() async throws {
      _ = try await call("window.peer.video.pause(); return 'ok'")
    }

    /// What the receiver is doing now.
    public func status() async throws -> Status {
      let json = try await call(
        """
        const {video:v, stream, connection} = window.peer
        const has = kind => stream.getTracks().some(t=>t.kind===kind && t.readyState==='live' && !t.muted)
        return JSON.stringify({connection:connection.connectionState, paused:v.paused, muted:v.muted,
          audio:has('audio'), video:has('video'), width:v.videoWidth, height:v.videoHeight, seconds:v.currentTime})
        """)
      return try JSONDecoder().decode(Status.self, from: Data(json.utf8))
    }

    private static let connect = """
      if (!isSecureContext || location.origin !== 'https://xvp.invalid') throw Error()
      const media = offer.split(/\\r?\\n/).filter(l=>l.startsWith('m=')).map(l=>l.split(' ')[0])
      if (!media.length || new Set(media).size !== media.length ||
          media.some(k => k!=='m=video' && k!=='m=audio')) throw Error()
      const connection = new RTCPeerConnection({iceServers:servers})
      const video = document.querySelector('video')
      const stream = new MediaStream()
      const candidates = []
      window.peer = {video, stream, connection, candidates, received:0}
      connection.onicecandidate = ({candidate}) => {
        if (!candidate) return
        const json = JSON.stringify(candidate.toJSON())
        if (json.length>4096 || candidates.length>=128) { connection.close(); return }
        candidates.push(json)
      }
      connection.ontrack = ({track}) => stream.addTrack(track)
      video.srcObject = stream
      await connection.setRemoteDescription({type:'offer',sdp:offer})
      for (const t of connection.getTransceivers()) t.direction = 'recvonly'
      const answer = await connection.createAnswer()
      await connection.setLocalDescription(answer)
      return answer.sdp
      """

    private func call(_ body: String, _ arguments: [String: Any] = [:]) async throws -> String {
      try Task.checkCancellation()
      guard !closed, started, pending.count < 8 else { throw XVPError.invalidSource }
      let id = UUID()
      let timeout = Task { [weak self] in
        try await Task.sleep(for: .seconds(8))
        guard let self, let call = pending.removeValue(forKey: id) else { return }
        call.resume(throwing: XVPError.timedOut)
        close()
      }
      defer { timeout.cancel() }
      return try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { continuation in
          pending[id] = continuation
          web.callAsyncJavaScript(body, arguments: arguments, in: nil, in: .page) {
            [weak self] result in
            guard let call = self?.pending.removeValue(forKey: id) else { return }
            if case .success(let value) = result, let string = value as? String {
              call.resume(returning: string)
            } else {
              // Do not surface WebKit exception details or signaling data.
              call.resume(throwing: XVPError.invalidSource)
            }
          }
        }
      } onCancel: {
        Task { @MainActor [weak self] in
          if self?.pending[id] != nil { self?.close() }
        }
      }
    }

    /// Wait for confirmation that the receiving peer closed before detaching.
    public func shutdown() async throws {
      guard !closed else { return }
      defer { close() }
      guard started else { return }
      let state = try await call(
        """
        const {connection, video, stream} = window.peer
        connection.onicecandidate = connection.ontrack = null
        video.pause()
        video.srcObject = null
        connection.close()
        for (const track of stream.getTracks()) track.stop()
        return connection.connectionState
        """)
      guard state == "closed" else { throw XVPError.invalidSource }
    }

    /// Discard this receiver. Cancelling an in-flight script also closes it.
    public func close() {
      guard !closed else { return }
      closed = true
      for call in pending.values { call.resume(throwing: CancellationError()) }
      pending.removeAll()
      web.stopLoading()
      web.removeFromSuperview()
      web.loadHTMLString("", baseURL: nil)
    }

    isolated deinit { close() }
  }
#endif
