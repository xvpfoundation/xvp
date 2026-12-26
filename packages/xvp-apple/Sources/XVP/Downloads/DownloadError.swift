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
      if case .source(let error) = error { return ErrorLabels.text(error.reason, locale) }
      let words = words(error)
      return switch locale.language.languageCode?.identifier {
      case "fr": words.french
      case "es": words.spanish
      case "ar": words.arabic
      default: words.english
      }
    }

    private typealias Words = (english: String, french: String, spanish: String, arabic: String)

    private static func words(_ error: DownloadError) -> Words {
      switch error {
      case .live:
        (
          "A live stream cannot be downloaded.", "Un direct ne peut pas être téléchargé.",
          "Una emisión en directo no se puede descargar.", "لا يمكن تنزيل بث مباشر."
        )
      case .protected:
        (
          "This video is protected and cannot be downloaded.",
          "Cette vidéo est protégée et ne peut pas être téléchargée.",
          "Este vídeo está protegido y no se puede descargar.",
          "هذا الفيديو محمي ولا يمكن تنزيله."
        )
      case .noParts:
        (
          "This server does not support downloads.",
          "Ce serveur ne permet pas les téléchargements.",
          "Este servidor no permite descargas.", "هذا الخادم لا يدعم التنزيل."
        )
      case .noSpace:
        (
          "There is not enough space on this device.",
          "Il n’y a pas assez d’espace sur cet appareil.",
          "No hay espacio suficiente en este dispositivo.",
          "لا توجد مساحة كافية على هذا الجهاز."
        )
      case .notWritten, .source:
        (
          "The download could not be saved.", "Le téléchargement n’a pas pu être enregistré.",
          "No se pudo guardar la descarga.", "تعذر حفظ التنزيل."
        )
      }
    }
  }
#endif
