import Foundation

/// The words of the menus. The vocabulary matches packages/xvp-web/src/labels.ts.
struct MenuLabels {
  let settings, speed, quality, automatic, audio, subtitles, chapters, off, volume: String
  let ad, of, skipAd: String
  let generated, translation: String

  init(_ locale: Locale) {
    switch locale.language.languageCode?.identifier {
    case "fr":
      settings = "Réglages"
      speed = "Vitesse de lecture"
      quality = "Qualité"
      automatic = "Automatique"
      audio = "Audio"
      subtitles = "Sous-titres"
      chapters = "Chapitres"
      off = "Désactivés"
      volume = "Volume"
      ad = "Publicité"
      of = "sur"
      skipAd = "Passer la publicité"
      generated = "généré automatiquement"
      translation = "traduction"
    case "es":
      settings = "Ajustes"
      speed = "Velocidad de reproducción"
      quality = "Calidad"
      automatic = "Automática"
      audio = "Audio"
      subtitles = "Subtítulos"
      chapters = "Capítulos"
      off = "Desactivados"
      volume = "Volumen"
      ad = "Anuncio"
      of = "de"
      skipAd = "Omitir anuncio"
      generated = "generado automáticamente"
      translation = "traducción"
    case "ar":
      settings = "الإعدادات"
      speed = "سرعة التشغيل"
      quality = "الجودة"
      automatic = "تلقائي"
      audio = "الصوت"
      subtitles = "الترجمة"
      chapters = "الفصول"
      off = "إيقاف"
      volume = "مستوى الصوت"
      ad = "إعلان"
      of = "من"
      skipAd = "تخطي الإعلان"
      generated = "مُولّد آليًا"
      translation = "مترجم"
    default:
      settings = "Settings"
      speed = "Playback speed"
      quality = "Quality"
      automatic = "Auto"
      audio = "Audio"
      subtitles = "Subtitles"
      chapters = "Chapters"
      off = "Off"
      volume = "Volume"
      ad = "Ad"
      of = "of"
      skipAd = "Skip ad"
      generated = "auto-generated"
      translation = "translation"
    }
  }

  /// Which ad of a break it is, such as "Ad 1 of 2", or only "Ad" if it is alone.
  func ad(_ index: Int, of count: Int) -> String {
    count > 1 ? "\(ad) \((index + 1).formatted()) \(of) \(count.formatted())" : ad
  }
}
