import Foundation
import XVP

extension PlaybackError {
  var macDescription: String {
    switch reason {
    case .invalidSource: String(localized: .macThisAddressDoesNotWork)
    case .network: String(localized: .macTheServerCannotBeReached)
    case .refused(let status) where status == 404 || status == 410:
      String(localized: .macTheServerDoesNotHaveThisFile(status))
    case .refused(let status): String(localized: .macTheServerRefusedTheRequest(status))
    case .missing: String(localized: .macTheFileIsNotThereAnyMore)
    case .timedOut: String(localized: .macTheServerTookTooLongToAnswer)
    case .unsupported: String(localized: .macThisFormatCannotBePlayedHere)
    case .damaged: String(localized: .macTheMediaIsDamagedOrIncomplete)
    case .cancelled: String(localized: .macPlaybackWasStopped)
    }
  }
}
