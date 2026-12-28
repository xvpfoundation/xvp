import Foundation
import Testing

@testable import MacUI

struct PlaybackControlsTests {
  @Test func endOfFilmHasNoNegativeZero() {
    #expect(Timecode.remaining(0, duration: 4) == "0:00")
    #expect(Timecode.remaining(21, duration: 60) == "−0:21")
    #expect(Timecode.remaining(0, duration: 3900) == "0:00:00")
  }

  @Test func controlsFitTheirContent() {
    #expect(TransportLayout.requiredWidth(102, 122, 118) == 374)
    #expect(TransportLayout.requiredWidth(118, 122, 102) == 374)
    #expect(TransportLayout.requiredWidth(28, 114, 28) == 186)
  }

  @Test func controlsAreRemembered() throws {
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    settings.tools = [.captions]
    #expect(Preferences(store: store).tools == [.captions])
  }

  @Test func keyboardPreventsHiddenControls() {
    let chrome = Chrome()
    chrome.hold(.keyboard, true)
    chrome.hide()
    #expect(chrome.isVisible)
    chrome.hold(.keyboard, false)
    chrome.hide()
    #expect(!chrome.isVisible)
  }
}
