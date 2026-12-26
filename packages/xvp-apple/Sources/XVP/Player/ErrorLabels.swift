import Foundation

/// What went wrong, in the words of a viewer.
enum ErrorLabels {
  static func text(_ reason: PlaybackError.Reason, _ locale: Locale) -> String {
    switch locale.language.languageCode?.identifier {
    case "fr": french(reason)
    case "es": spanish(reason)
    case "ar": arabic(reason)
    default: english(reason)
    }
  }

  private static func isMissing(_ status: Int) -> Bool { status == 404 || status == 410 }

  private static func english(_ reason: PlaybackError.Reason) -> String {
    switch reason {
    case .invalidSource: "This address does not work."
    case .network: "The server cannot be reached."
    case .refused(let status) where isMissing(status):
      "The server does not have this file (\(status))."
    case .refused(let status): "The server refused the request (\(status))."
    case .missing: "The file is not there any more."
    case .timedOut: "The server took too long to answer."
    case .unsupported: "This format cannot be played here."
    case .damaged: "The media is damaged or incomplete."
    case .cancelled: "Playback was stopped."
    }
  }

  private static func french(_ reason: PlaybackError.Reason) -> String {
    switch reason {
    case .invalidSource: "Cette adresse ne fonctionne pas."
    case .network: "Le serveur est injoignable."
    case .refused(let status) where isMissing(status):
      "Le serveur n’a pas ce fichier (\(status))."
    case .refused(let status): "Le serveur a refusé la demande (\(status))."
    case .missing: "Le fichier n’est plus là."
    case .timedOut: "Le serveur a mis trop de temps à répondre."
    case .unsupported: "Ce format ne peut pas être lu ici."
    case .damaged: "Le média est endommagé ou incomplet."
    case .cancelled: "La lecture a été arrêtée."
    }
  }

  private static func spanish(_ reason: PlaybackError.Reason) -> String {
    switch reason {
    case .invalidSource: "Esta dirección no funciona."
    case .network: "No se puede acceder al servidor."
    case .refused(let status) where isMissing(status):
      "El servidor no tiene este archivo (\(status))."
    case .refused(let status): "El servidor rechazó la solicitud (\(status))."
    case .missing: "El archivo ya no está."
    case .timedOut: "El servidor tardó demasiado en responder."
    case .unsupported: "Este formato no se puede reproducir aquí."
    case .damaged: "El contenido está dañado o incompleto."
    case .cancelled: "La reproducción se detuvo."
    }
  }

  private static func arabic(_ reason: PlaybackError.Reason) -> String {
    switch reason {
    case .invalidSource: "هذا العنوان لا يعمل."
    case .network: "تعذر الوصول إلى الخادم."
    case .refused(let status) where isMissing(status):
      "الملف غير موجود على الخادم (\(status))."
    case .refused(let status): "رفض الخادم الطلب (\(status))."
    case .missing: "لم يعد الملف موجودًا."
    case .timedOut: "استغرق الخادم وقتًا طويلًا للرد."
    case .unsupported: "لا يمكن تشغيل هذا التنسيق هنا."
    case .damaged: "الوسائط تالفة أو غير مكتملة."
    case .cancelled: "توقف التشغيل."
    }
  }
}
