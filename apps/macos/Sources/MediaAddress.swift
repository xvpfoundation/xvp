import Foundation
import XVP

/// Decides what this application opens.
enum MediaAddress {
  /// Why an address cannot be opened, for whoever typed it.
  struct Refusal: LocalizedError {
    let errorDescription: String?
  }

  /// Read what somebody typed.
  static func url(from text: String) throws(Refusal) -> URL {
    var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if !text.contains("://") { text = "https://" + text }
    guard let url = URL(string: text), url.host()?.isEmpty == false else {
      throw Refusal(errorDescription: String(localized: .macThisIsNotAnAddress))
    }
    guard ["http", "https"].contains(url.scheme?.lowercased()) else {
      throw Refusal(errorDescription: String(localized: .macAnAddressHasToBeginWithHttp))
    }
    guard accepts(url) else {
      throw Refusal(
        errorDescription: String(localized: .macAnAddressWithAPasswordIsNot))
    }
    return url
  }

  /// A service receives arbitrary selected prose. Only an explicit link is a request to play.
  static func selection(_ text: String) throws(Refusal) -> URL {
    let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard value.utf8.count <= 8192, !value.contains(where: \.isWhitespace),
      value.lowercased().hasPrefix("https://") || value.lowercased().hasPrefix("http://")
    else { throw Refusal(errorDescription: String(localized: .macSelectAddress)) }
    return try url(from: value)
  }

  static func accepts(_ url: URL) -> Bool {
    // The films of a folder become a playlist.
    if url.isFileURL { return true }
    // The window shows the address, and a password has no place there.
    return ["http", "https"].contains(url.scheme?.lowercased())
      && url.host()?.isEmpty == false && url.user() == nil && url.password() == nil
  }

  static func title(_ url: URL) -> String {
    MediaSource(url).suggestedTitle ?? String(localized: .macXvp)
  }
}
