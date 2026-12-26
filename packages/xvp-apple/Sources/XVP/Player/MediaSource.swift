import AVFoundation
import XVPBridge

/// Something to play.
///
/// A URL is a source by itself, so most applications never name this type:
///
///     try await player.open(url)
public struct MediaSource: Sendable {
  /// What the address leads to, for one that does not say.
  public enum Kind: Sendable {
    /// A manifest that lists segments: HLS, DASH or Smooth Streaming.
    case stream
    /// One file with everything in it.
    case file
  }

  enum Origin: Sendable {
    case url(URL)
    case bytes(XVPByteSource)
    /// A stream that was downloaded.
    case stored(StoredMedia)
    case asset(AVURLAsset, keys: ContentKeys?)
  }

  private(set) var origin: Origin
  /// Looks for the files of a download that was not complete when this source was made.
  var download: (@MainActor @Sendable () -> StoredMedia?)?
  /// Other places with the same show, for when the first one is down or silent.
  public var backups: [URL] = []
  /// Set this if the address and the first bytes do not tell.
  public var kind: Kind?
  /// Sent with each request to the server of this source, and to no other server.
  /// ``PlaybackRoute/system`` cannot send them.
  public var headers: [String: String] = [:]
  /// Changes each request before it is sent, for example to sign it or to add a token
  /// that ends soon. It may ask another server first. The headers that it adds or changes do
  /// not go along when a server redirects to another one. ``PlaybackRoute/system`` does not
  /// call it.
  public var prepareRequest: RequestPreparation?
  /// Files with subtitles that belong to this source. Each is a track of the player, and is
  /// loaded once somebody wants to read it, with ``headers`` and ``prepareRequest``.
  public var subtitles: [SubtitleFile] = []

  public init(
    _ url: URL, kind: Kind? = nil, backups: [URL] = [], headers: [String: String] = [:]
  ) {
    origin = .url(url)
    self.kind = kind
    self.backups = backups
    self.headers = headers
  }

  /// Play bytes that the application has or can get.
  public init(_ bytes: ByteSource) { origin = .bytes(bytes) }

  /// Play a complete download, and ask no server for anything.
  init(_ media: StoredMedia) {
    if let film = media.film() {
      origin = .bytes(film)
    } else {
      origin = .stored(media)
      kind = .stream
    }
  }

  /// This source, or its files if they are all on the disk by now.
  @MainActor var now: MediaSource {
    guard let media = download?() else { return self }
    let stored = MediaSource(media)
    var source = self
    (source.origin, source.kind, source.download) = (stored.origin, stored.kind, nil)
    return source
  }

  /// Let the system's player play an asset, for protected or downloaded media.
  ///
  /// Add the asset to the key session first. The player keeps the session while the
  /// asset is open.
  public init(_ asset: AVURLAsset, keys: AVContentKeySession? = nil) {
    origin = .asset(asset, keys: keys.map(ContentKeys.init))
  }

  /// The address, unless the application supplies the bytes.
  public var url: URL? {
    switch origin {
    case .url(let url): url
    case .bytes: nil
    case .stored(let media): media.url
    case .asset(let asset, _): asset.url
    }
  }

  /// Whether the bytes are on this device, or come from the application.
  var isNearby: Bool {
    if case .stored = origin { return true }
    return url?.isFileURL ?? true
  }

  /// Whether the application has a say in the requests.
  var changesRequests: Bool { !headers.isEmpty || prepareRequest != nil }

  /// Whether the reader could find a DASH stream here, as far as one can say before that.
  var mayBeDASH: Bool { kind == .stream || url?.pathExtension.lowercased() == "mpd" }

  /// Whether the address says that this is a broadcast, which only the reader can play.
  var isBroadcast: Bool {
    url?.absoluteString.withCString { xvp_apple_v1_is_broadcast($0) != 0 } ?? false
  }

  /// What to call this until it says so itself: the name of the file. Many streams have the
  /// same file name, such as `master.m3u8`. Then it is the folder, or the server. What could
  /// be a password or a token in the address is never part of it.
  public var suggestedTitle: String? {
    guard let url else { return nil }
    let path = url.path(percentEncoded: false)
    guard let title = path.withCString({ xvp_apple_v1_title($0, url.isFileURL ? 1 : 0) })
    else { return url.host() }
    defer { xvp_apple_v1_free_link(title) }
    return String(cString: title)
  }
}

/// A key session on its way to the system's player, which is the only one to touch it.
struct ContentKeys: @unchecked Sendable {
  let session: AVContentKeySession
}

/// Changes a request before it is sent.
public typealias RequestPreparation =
  @Sendable (_ request: URLRequest, _ purpose: RequestPurpose) async throws -> URLRequest

/// What a request is for.
public enum RequestPurpose: Sendable, Hashable {
  /// What describes a stream.
  case manifest
  /// Pictures or sound.
  case media
  /// A key that opens encrypted media.
  case key
  /// Subtitles.
  case subtitles
  /// Pictures for the timeline.
  case preview
  /// The time, or which server to prefer.
  case service
}
