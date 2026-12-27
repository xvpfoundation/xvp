#if !os(tvOS)
  import Foundation

  /// Why something cannot be downloaded. It never contains an address or a secret.
  public enum DownloadError: Error, Sendable, Equatable {
    /// A live stream has no end that could be stored.
    case live
    /// The stream needs a licence from a server.
    case protected
    /// The server does not say how long the file is, or gives no parts of it. Then a download
    /// could not go on after a stop.
    case noParts
    /// The disk is full, or has too little room for the whole film.
    case noSpace
    /// The files cannot be written, for another reason than that.
    case notWritten
    /// The source cannot be loaded, or this device could not play it.
    case source(PlaybackError)
  }

  extension DownloadError {
    init(_ failure: CoreFailure) {
      self =
        switch failure.code {
        case "live": .live
        case "licence": .protected
        case "length": .noParts
        case "space": .noSpace
        case "storage": .notWritten
        default: .source(PlaybackError(failure))
        }
    }
  }

  extension DownloadError: LocalizedError {
    /// For the viewer, in their language.
    public var errorDescription: String? { DownloadLabels.text(self, .current) }
  }

  /// What went wrong, in the words of a viewer.
  enum DownloadLabels {
    static func text(_ error: DownloadError, _ locale: Locale) -> String {
      let strings = PlaybackStrings(locale)
      return switch error {
      case .live: strings("download.live")
      case .protected: strings("download.protected")
      case .noParts: strings("download.noParts")
      case .noSpace: strings("download.noSpace")
      case .notWritten: strings("download.notWritten")
      case .source(let error): ErrorLabels.text(error.reason, locale)
      }
    }
  }
#endif
