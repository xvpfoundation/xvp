import Foundation
import Testing

@testable import XVP

struct MediaSourceTests {
  @Test(arguments: [
    ("https://example.com/films/Night%20Signal.mp4", "Night Signal"),
    ("https://example.com/night-signal/master.m3u8?token=1", "night-signal"),
    ("https://example.com/night-signal.ism/Manifest", "night-signal"),
    ("https://example.com/index.m3u8", "example.com"),
    ("https://example.com/", "example.com"),
    ("https://example.com", "example.com"),
    ("https://example.com/live/viewer/104.ts", "104"),
    // A folder can be a password, and a name can be a token.
    ("https://example.com/live/viewer/summer/index.m3u8", "example.com"),
    ("https://example.com/0f1e2d3c4b5a69788796a5b4.ts", "example.com"),
    ("file:///films/index.mp4", "index"),
    ("file:///films/0f1e2d3c4b5a69788796a5b4%20%C3%BC.mp4", "0f1e2d3c4b5a69788796a5b4 ü"),
  ]) func aSourceHasANameBeforeItOpens(address: String, title: String) throws {
    #expect(try MediaSource(#require(URL(string: address))).suggestedTitle == title)
  }
}
