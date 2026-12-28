import Foundation

/// SDK clients can request a particular language independently of the host app.
struct PlaybackStrings {
  private let bundle: Bundle
  let usesTranslation: Bool

  init(_ locale: Locale) {
    let code = locale.language.languageCode?.identifier ?? "en"
    let resources = Bundle.module
    let language = code == "ar" ? "ar" : "en"
    usesTranslation = language != "en"
    bundle =
      resources.url(forResource: language, withExtension: "lproj").flatMap(Bundle.init(url:))
      ?? resources
  }

  func callAsFunction(_ key: String) -> String {
    bundle.localizedString(forKey: key, value: nil, table: nil)
  }
}
