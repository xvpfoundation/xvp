import Foundation

/// XVP owns the sample transport. AVKit owns native controls. Match the
/// action vocabulary in packages/xvp-web/src/labels.ts, including fallback.
struct ControlLabels {
  private let locale: Locale
  private let language: String
  let unavailable: String
  let play, pause, replay: String
  let mute, unmute, seek: String
  let live, goLive, enterPip, exitPip: String
  let loading: String
  let showControls, hideControls, dismiss: String
  private let separator: String
  /// What stands around the time that a viewer is behind.
  private let fromLive: (before: String, after: String)
  private let pipUnavailable: String?

  init(_ locale: Locale) {
    self.locale = locale
    language = locale.language.languageCode?.identifier ?? "en"
    switch language {
    case "fr":
      unavailable = "Indisponible"
      (play, pause, replay) = ("Lire", "Pause", "Relire")
      (mute, unmute, seek) = ("Couper le son", "Rétablir le son", "Position de lecture")
      (live, goLive) = ("DIRECT", "En direct")
      (enterPip, exitPip) = ("Image dans l’image", "Quitter le mode image dans l’image")
      showControls = "Afficher les commandes de lecture"
      hideControls = "Masquer les commandes de lecture"
      dismiss = "OK"
      separator = " sur "
      (loading, fromLive) = ("Chargement…", ("", " par rapport au direct"))
      pipUnavailable = "Le mode image dans l’image est indisponible."
    case "es":
      unavailable = "No disponible"
      (play, pause, replay) = ("Reproducir", "Pausar", "Volver a reproducir")
      (mute, unmute, seek) = ("Silenciar", "Activar sonido", "Posición de reproducción")
      (live, goLive) = ("DIRECTO", "En directo")
      (enterPip, exitPip) = ("Imagen en imagen", "Salir de imagen en imagen")
      showControls = "Mostrar controles de reproducción"
      hideControls = "Ocultar controles de reproducción"
      dismiss = "Aceptar"
      separator = " de "
      (loading, fromLive) = ("Cargando…", ("", " respecto al directo"))
      pipUnavailable = "El modo imagen en imagen no está disponible."
    case "ar":
      unavailable = "غير متاح"
      (play, pause, replay) = ("تشغيل", "إيقاف مؤقت", "إعادة التشغيل")
      (mute, unmute, seek) = ("كتم الصوت", "إلغاء كتم الصوت", "موضع التشغيل")
      (live, goLive) = ("مباشر", "الانتقال إلى البث المباشر")
      (enterPip, exitPip) = ("صورة داخل صورة", "الخروج من وضع صورة داخل صورة")
      showControls = "إظهار عناصر التحكم في التشغيل"
      hideControls = "إخفاء عناصر التحكم في التشغيل"
      dismiss = "موافق"
      separator = " من "
      (loading, fromLive) = ("جارٍ التحميل…", ("متأخر عن البث المباشر بـ ", ""))
      pipUnavailable = "وضع صورة داخل صورة غير متاح."
    default:
      unavailable = "Unavailable"
      (play, pause, replay) = ("Play", "Pause", "Replay")
      (mute, unmute, seek) = ("Mute", "Unmute", "Playback position")
      (live, goLive) = ("LIVE", "Go live")
      (enterPip, exitPip) = ("Picture in Picture", "Stop Picture in Picture")
      showControls = "Show playback controls"
      hideControls = "Hide playback controls"
      dismiss = "OK"
      separator = " of "
      (loading, fromLive) = ("Loading…", ("", " from live"))
      pipUnavailable = nil
    }
  }

  func transport(playing: Bool, ended: Bool) -> String {
    playing ? pause : (ended ? replay : play)
  }

  /// What a button says that goes back, or forward if there are more than zero seconds.
  func skip(by seconds: TimeInterval) -> String {
    let isBack = seconds < 0
    let value = abs(seconds)
    let amount = value.formatted(.number.precision(.fractionLength(0...1)).locale(locale))
    switch language {
    case "fr":
      return "\(isBack ? "Reculer" : "Avancer") de \(amount) \(value < 2 ? "seconde" : "secondes")"
    case "es":
      return "\(isBack ? "Retroceder" : "Avanzar") \(amount) \(value == 1 ? "segundo" : "segundos")"
    case "ar":
      let way = isBack ? "رجوع" : "تقديم"
      if value == 1 { return "\(way) ثانية واحدة" }
      if value == 2 { return "\(way) ثانيتين" }
      let few = (3...10).contains(value.truncatingRemainder(dividingBy: 100))
      return "\(way) \(amount) \(few ? "ثوانٍ" : "ثانية")"
    default:
      return "\(isBack ? "Back" : "Forward") \(amount) \(value == 1 ? "second" : "seconds")"
    }
  }

  func position(_ elapsed: String, _ duration: String) -> String {
    elapsed + separator + duration
  }

  /// Where a viewer is in a source. The window of a live stream moves all the time, so there it
  /// is how far behind they are.
  func place(_ time: TimeInterval, in timeline: MediaTimeline) -> String {
    let range = timeline.seekableRange
    guard timeline.isLive else {
      return position(
        Stamp.text(time - range.lowerBound, locale: locale),
        Stamp.text(range.upperBound - range.lowerBound, locale: locale))
    }
    guard time < timeline.liveEdge - 5 else { return live }
    let behind = Stamp.text(range.upperBound - time, locale: locale)
    return fromLive.before + behind + fromLive.after
  }

  func failure(_ reason: String) -> String { pipUnavailable ?? reason }

  #if os(tvOS)
    func buffered(_ seconds: Double, locale: Locale) -> String {
      let fraction = seconds > 0 && seconds < 1
      let value = seconds.rounded(.down)
      let amount = value.formatted(.number.locale(locale))
      switch language {
      case "fr":
        let unit = value <= 1 ? "seconde" : "secondes"
        return "En mémoire tampon : " + (fraction ? "moins d’une seconde" : "\(amount) \(unit)")
      case "es":
        let unit = value == 1 ? "segundo" : "segundos"
        return "En el búfer: " + (fraction ? "menos de un segundo" : "\(amount) \(unit)")
      case "ar":
        if fraction { return "تم تخزين أقل من ثانية مؤقتًا" }
        if value == 1 { return "تم تخزين ثانية واحدة مؤقتًا" }
        if value == 2 { return "تم تخزين ثانيتين مؤقتًا" }
        let unit = (3...10).contains(value.truncatingRemainder(dividingBy: 100)) ? "ثوانٍ" : "ثانية"
        return "تم تخزين \(amount) \(unit) مؤقتًا"
      default:
        if fraction { return "less than 1 second buffered" }
        return "\(amount) " + (value == 1 ? "second" : "seconds") + " buffered"
      }
    }
  #endif
}
