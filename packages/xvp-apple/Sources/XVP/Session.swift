import Foundation
import XVPBridge

/// The Swift owner of one Rust session. A replacement source gets a new budget.
final class Session {
  let id: UInt64
  var endpoint: Int { Int(xvp_apple_v1_endpoint(id)) }

  private let start = DispatchTime.now().uptimeNanoseconds
  private var elapsed: UInt64 { (DispatchTime.now().uptimeNanoseconds - start) / 1_000_000 }

  init(backups: UInt8 = 0) {
    id = backups == 0 ? xvp_apple_v1_create() : xvp_apple_v1_create_with_backups(backups)
    xvp_apple_v1_observe(id, 0, .open)
  }

  deinit { xvp_apple_v1_release(id) }

  func record(_ event: XVPObservation) {
    xvp_apple_v1_observe(id, elapsed, event)
  }

  func liveRate(target: Double, behind: Double, buffered: Double) -> Float {
    func milliseconds(_ seconds: Double) -> UInt64 {
      seconds.isFinite ? UInt64(min(max(seconds, 0), 1e12) * 1000) : 0
    }
    return Float(
      xvp_apple_v1_live_rate(
        id, elapsed, milliseconds(target), milliseconds(behind), milliseconds(buffered)))
  }

  func report() -> String? {
    guard let json = xvp_apple_v1_report(id, elapsed) else { return nil }
    defer { xvp_apple_v1_free_link(json) }
    return String(validatingCString: json)
  }

  func send(_ event: XVPEvent, position: Double, status: UInt16 = 0) -> XVPTransition {
    // A broadcast goes on while the device sleeps.
    let uptime = PlayerCore.now() / 1_000_000
    let milliseconds = position.isFinite ? min(max(position, 0), 1e12) * 1000 : 0
    return xvp_apple_v1_step(id, event, uptime, UInt64(milliseconds), status)
  }

  /// Seconds into a finite item where the connection for an open action
  /// starts. Zero for live media, which rejoins at its edge.
  var resume: Double { Double(xvp_apple_v1_resume(id)) / 1000 }
}

extension Error {
  /// Whether the transport failed, as opposed to the media being unplayable.
  var isTransportFailure: Bool {
    var next: NSError? = self as NSError
    for _ in 0..<4 {
      guard let error = next else { break }
      if error.domain == NSURLErrorDomain || error.domain == NSPOSIXErrorDomain { return true }
      next = error.userInfo[NSUnderlyingErrorKey] as? NSError
    }
    return false
  }
}

/// Failures never include the source URL or credentials.
public enum XVPError: Error, Equatable, LocalizedError {
  /// The address, the options or other input is not allowed.
  case invalidSource
  /// The media could not be loaded or played. The code is an HTTP status, or a number from the
  /// reader or the system.
  case playbackFailed(code: Int)
  /// It took too long.
  case timedOut
  /// The connection was lost, and trying again did not help.
  case retryLimitReached
  /// The player cannot go to this position, or the position is not in the item.
  case seekUnavailable
  /// The delay is more than 0.2 seconds, or the reader does not play.
  case audioDelayUnavailable

  /// For the viewer, in English.
  public var errorDescription: String? {
    switch self {
    case .invalidSource: "Choose a local file or an HTTP or HTTPS media URL."
    case .playbackFailed(let code): "The media could not be played (code \(code))."
    case .timedOut: "The media took too long to load."
    case .retryLimitReached: "The media could not reconnect."
    case .audioDelayUnavailable:
      "Audio correction requires the XVP reader and a delay within ±200 ms."
    case .seekUnavailable: "Seeking is unavailable at this position."
    }
  }
}
