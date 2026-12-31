import Foundation
import Testing

@testable import MacUI

struct MediaAddressTests {
  @Test func servicesMenuOffersPlaybackForASelectedLink() throws {
    let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../Info.plist").standardizedFileURL
    let plist =
      try PropertyListSerialization.propertyList(
        from: Data(contentsOf: url), format: nil) as? [String: Any]
    let services = try #require(plist?["NSServices"] as? [[String: Any]])
    let service = try #require(services.first { $0["NSMessage"] as? String == "playSelection" })
    let context = try #require(service["NSRequiredContext"] as? [String: String])
    #expect(context["NSTextContent"] == "URL")
  }

  @Test func aServiceAcceptsOneExplicitWebAddress() throws {
    for number in 0..<500 {
      let link = "https://example.com/a%20film/\(number).mp4?q=a%20b"
      #expect(try MediaAddress.selection("  \(link)\n").absoluteString == link)
      #expect(throws: MediaAddress.Refusal.self) { try MediaAddress.selection(link + "\n" + link) }
    }
    for text in [
      "file:///tmp/Film.mp4", "https://name:secret@example.com", "some text", "one",
      "https://example.com/a https://example.com/b", "ftp://example.com/film", "",
    ] {
      let refusal = #expect(throws: MediaAddress.Refusal.self) { try MediaAddress.selection(text) }
      #expect(refusal?.errorDescription?.contains("secret") == false)
    }
  }

  @Test(arguments: [
    ("https://example.com/film.m3u8", "https://example.com/film.m3u8"),
    ("  example.com/film.mp4\n", "https://example.com/film.mp4"),
    ("http://127.0.0.1:8080/live", "http://127.0.0.1:8080/live"),
  ])
  func anAddressIsReadAsPeopleTypeIt(text: String, address: String) throws {
    #expect(try MediaAddress.url(from: text).absoluteString == address)
  }

  @Test(arguments: [
    "", "   ", "file:///etc/hosts", "ftp://example.com/a.mp4", "https://",
    "https://name:secret@example.com/a.mp4", "javascript://alert(1)",
  ])
  func whatIsNoMediaAddressIsRefused(text: String) {
    #expect(throws: MediaAddress.Refusal.self) { try MediaAddress.url(from: text) }
  }

  @Test func aRefusalSaysWhy() {
    let secret = #expect(throws: MediaAddress.Refusal.self) {
      try MediaAddress.url(from: "https://name:secret@example.com/a.mp4")
    }
    #expect(secret?.errorDescription?.contains("password") == true)
    #expect(secret?.errorDescription?.contains("secret") == false)
    let scheme = #expect(throws: MediaAddress.Refusal.self) {
      try MediaAddress.url(from: "ftp://example.com/a.mp4")
    }
    #expect(scheme?.errorDescription?.contains("http://") == true)
  }

  @Test func filesAndFoldersAreAccepted() {
    #expect(MediaAddress.accepts(URL(filePath: "/tmp/a.mkv", directoryHint: .notDirectory)))
    #expect(MediaAddress.accepts(URL(filePath: "/tmp/", directoryHint: .isDirectory)))
  }

  @Test func aTitleNamesTheFileOrTheServer() throws {
    #expect(MediaAddress.title(URL(filePath: "/films/My Video.mp4")) == "My Video")
    let server = try #require(URL(string: "https://example.com/"))
    #expect(MediaAddress.title(server) == "example.com")
  }
}
