import Foundation

/// What people call a number of loudspeakers.
nonisolated enum ChannelName {
  static func of(_ count: Int?) -> String? {
    switch count {
    case nil: nil
    case 1: String(localized: .macMono)
    case 2: String(localized: .macStereo)
    case 6: "5.1"
    case 8: "7.1"
    case let count?: String(localized: .macChannelCount(count))
    }
  }
}
