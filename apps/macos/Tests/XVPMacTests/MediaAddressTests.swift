import Foundation
import Testing

@testable import XVPMac

struct MediaAddressTests {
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
    #expect(MediaAddress.title(URL(filePath: "/films/Night Signal.mp4")) == "Night Signal")
    let server = try #require(URL(string: "https://example.com/"))
    #expect(MediaAddress.title(server) == "example.com")
  }
}
