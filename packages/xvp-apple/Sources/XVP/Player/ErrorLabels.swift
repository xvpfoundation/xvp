import Foundation

/// What went wrong, in the words of a viewer.
enum ErrorLabels {
  static func text(_ reason: PlaybackError.Reason, _ locale: Locale) -> String {
    let strings = PlaybackStrings(locale)
    return switch reason {
    case .invalidSource: strings("error.invalidSource")
    case .network: strings("error.network")
    case .refused(let status) where status == 404 || status == 410:
      String(format: strings("error.gone"), String(status))
    case .refused(let status):
      String(format: strings("error.refused"), String(status))
    case .missing: strings("error.missing")
    case .timedOut: strings("error.timedOut")
    case .unsupported: strings("error.unsupported")
    case .damaged: strings("error.damaged")
    case .cancelled: strings("error.cancelled")
    }
  }
}
