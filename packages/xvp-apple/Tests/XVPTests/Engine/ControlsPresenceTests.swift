import Testing

@testable import XVP

@MainActor struct ControlsPresenceTests {
  private func playing() -> ControlsPresence {
    let presence = ControlsPresence()
    presence.canBeDismissed = true
    presence.hides = true
    return presence
  }

  @Test func theyGoByThemselvesOnlyWhileTheVideoPlays() async throws {
    let presence = playing()
    presence.show(for: .milliseconds(10))
    let deadline = ContinuousClock.now + .seconds(5)
    while presence.isVisible, ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(10))
    }
    #expect(!presence.isVisible)
    presence.hides = false
    #expect(presence.isVisible)
    presence.show(for: .milliseconds(10))
    try await Task.sleep(for: .milliseconds(100))
    #expect(presence.isVisible)
  }

  @Test func aViewerSendsThemAwayWhileTheVideoIsPausedToo() {
    let presence = playing()
    presence.hides = false
    presence.dismiss()
    #expect(!presence.isVisible)
    presence.toggle()
    #expect(presence.isVisible)
    presence.toggle()
    #expect(!presence.isVisible)
    // Something went wrong, and the controls tell what.
    presence.canBeDismissed = false
    #expect(presence.isVisible)
    presence.dismiss()
    #expect(presence.isVisible)
  }

  @Test func theyStayAwayWhenTheVideoGoesOn() {
    let presence = playing()
    presence.hides = false
    presence.dismiss()
    presence.hides = true
    #expect(!presence.isVisible)
    // It stops, and nobody asked for that.
    presence.hides = false
    #expect(presence.isVisible)
  }

  @Test func whoeverHoldsThemKeepsThem() async throws {
    let presence = playing()
    presence.isHeld = true
    presence.show(for: .milliseconds(10))
    try await Task.sleep(for: .milliseconds(100))
    #expect(presence.isVisible)
    // A menu is open, and Back is for the controls.
    presence.dismiss()
    #expect(!presence.isVisible)
  }
}
