import Foundation

/// Reads what somebody typed as an address.
enum MediaAddress {
  /// Why an address cannot be opened, for whoever typed it.
  struct Refusal: LocalizedError {
    let errorDescription: String?
  }

  static func url(from text: String) throws(Refusal) -> URL {
    var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if !text.contains("://") { text = "https://" + text }
    guard let url = URL(string: text), url.host()?.isEmpty == false else {
      throw Refusal(errorDescription: String(localized: "This is not an address."))
    }
    guard ["http", "https"].contains(url.scheme?.lowercased()) else {
      throw Refusal(
        errorDescription: String(localized: "An address has to begin with http:// or https://."))
    }
    guard url.user() == nil, url.password() == nil else {
      throw Refusal(
        errorDescription: String(
          localized: "An address with a password is not opened, because it would stay in the list.")
      )
    }
    return url
  }
}
