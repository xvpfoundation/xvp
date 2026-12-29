import Foundation

/// The words of the menus. The vocabulary matches packages/xvp-web/src/labels.ts.
struct MenuLabels {
  let settings, speed, quality, automatic, audio, subtitles, chapters, off, volume: String
  let ad, of, skipAd: String
  let generated, translation, secondLanguage: String

  init(_ locale: Locale) {
    let strings = PlaybackStrings(locale)
    settings = strings("menu.settings")
    speed = strings("menu.speed")
    quality = strings("menu.quality")
    automatic = strings("menu.automatic")
    audio = strings("menu.audio")
    subtitles = strings("menu.subtitles")
    secondLanguage = strings("menu.secondLanguage")
    chapters = strings("menu.chapters")
    off = strings("menu.off")
    volume = strings("menu.volume")
    ad = strings("menu.ad")
    of = strings("menu.of")
    skipAd = strings("menu.skipAd")
    generated = strings("menu.generated")
    translation = strings("menu.translation")
  }

  /// Which ad of a break it is, such as "Ad 1 of 2", or only "Ad" if it is alone.
  func ad(_ index: Int, of count: Int) -> String {
    count > 1 ? "\(ad) \((index + 1).formatted()) \(of) \(count.formatted())" : ad
  }
}
