import Foundation

/// What a player is doing.
public enum PlaybackStatus: Sendable, Equatable {
  /// Nothing is open.
  case idle
  /// Nothing can be shown yet.
  case loading
  /// Ready, and waiting for ``Player/play()``.
  case paused
  /// The position moves on.
  case playing
  /// Wants to play, and media is on its way.
  case buffering
  /// The connection was lost. The next attempt starts by itself.
  case reconnecting(attempt: Int)
  /// Everything was played. ``Player/play()`` starts over.
  case ended
  /// Playback is over. Open a source to start again.
  case failed(PlaybackError)

  /// Whether a control should show that the viewer has to wait.
  public var isWaiting: Bool {
    switch self {
    case .loading, .buffering, .reconnecting: true
    default: false
    }
  }

  /// Whether something is open that can go on.
  public var isActive: Bool {
    switch self {
    case .idle, .failed: false
    default: true
    }
  }
}

/// Why something cannot be played. It never contains an address or a secret.
public struct PlaybackError: Error, Sendable, Equatable {
  /// More can follow in a later version.
  public enum Reason: Sendable, Equatable {
    /// The address or the options make no sense.
    case invalidSource
    /// The source cannot be reached, or the connection was lost for good.
    case network
    /// The server refused a request with this HTTP status.
    case refused(status: Int)
    /// The file is not there, or not any more.
    case missing
    /// The source took too long to answer.
    case timedOut
    /// This device, or this route, cannot play the source.
    case unsupported
    /// The media is damaged or incomplete.
    case damaged
    /// Another source was opened, or the player was closed.
    case cancelled
  }

  /// What went wrong, for an application that acts on it.
  public let reason: Reason
  /// For a log or a developer, in English.
  public let message: String

  init(_ reason: Reason, _ message: String) {
    self.reason = reason
    self.message = message
  }

  static let cancelled = Self(.cancelled, "Another source was opened, or the player was closed.")
}

extension PlaybackError: LocalizedError {
  /// For the viewer, in their language. ``message`` tells a developer more.
  public var errorDescription: String? { ErrorLabels.text(reason, .current) }
}

extension PlaybackError {
  init(_ failure: CoreFailure) {
    let reason: Reason =
      switch failure.code {
      case "http": failure.status.map(Reason.refused) ?? .network
      case "network": .network
      case "timeout": .timedOut
      case "unsupported": .unsupported
      // An address that the application or the system does not allow.
      case "source", "refused": .invalidSource
      default: .damaged
      }
    self.init(reason, failure.message)
  }
}

extension PlaybackError {
  /// Whether another route may play what one of them gave up on. It can have the decoder
  /// that is missing, or know a format that looks like damage to the first.
  var mayPlayElsewhere: Bool { reason == .unsupported || reason == .damaged }
}
