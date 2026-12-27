import Foundation
import Testing

@testable import MacUI

struct LocalizationTests {
  @Test func translatesEssentialActions() throws {
    let file = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../Sources/Resources/Localizable.xcstrings")
    let object = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any]
    let catalog = try #require(object?["strings"] as? [String: [String: Any]])
    #expect(!catalog.isEmpty)
    for (name, entry) in catalog {
      let languages = try #require(entry["localizations"] as? [String: Any])
      for locale in ["en", "ar", "de"] {
        #expect(languages[locale] != nil, "Missing \(locale) version of \(name)")
      }
    }
  }

  @Test func interfaceDirectionFollowsTheAppLanguage() throws {
    let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../Sources").standardizedFileURL
    let paths = try #require(
      FileManager.default.enumerator(at: source, includingPropertiesForKeys: nil))
    var physicalCoordinates: [String] = []
    for case let file as URL in paths where file.pathExtension == "swift" {
      let text = try String(contentsOf: file, encoding: .utf8)
      let overrides = text.components(separatedBy: ".leftToRight").count - 1
      #expect(overrides == (file.lastPathComponent == "Style.swift" ? 1 : 0))
      for line in text.split(separator: "\n") where line.contains(".playbackCoordinates()") {
        physicalCoordinates.append(file.lastPathComponent)
      }
      #expect(!text.contains(".rightToLeft"), "Forced direction in \(file.lastPathComponent)")
      #expect(!text.contains(".flipsForRightToLeftLayoutDirection("))
    }
    #expect(
      physicalCoordinates.sorted() == [
        "ControllerLayer.swift", "ControllerView.swift", "ControllerView.swift",
        "WelcomeView.swift",
      ])
  }
}
