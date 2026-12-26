#if os(tvOS)
  import Foundation
  import Testing

  @testable import XVP

  /// The remote of an Apple TV looks for a place while the film is paused.
  @Suite(.serialized) @MainActor struct RemoteScrubTests {
    private struct Stalled: Error {}

    private func wait(until isTrue: () -> Bool) async throws {
      let deadline = ContinuousClock.now + .seconds(10)
      while !isTrue() {
        guard ContinuousClock.now < deadline else { throw Stalled() }
        try await Task.sleep(for: .milliseconds(10))
      }
    }

    private func film() throws -> URL {
      try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    }

    @Test func pressesLookForAPlaceAndSelectPlaysFromThere() async throws {
      let player = Player.undisturbed()
      defer { player.close() }
      player.isMuted = true
      try await player.open(film())
      let length = try #require(player.duration)
      try await player.seek(to: length / 2)
      let start = player.currentTime
      var scan = XVPRemoteScan()
      scan.move(.left, player)
      let found = try #require(player.previewTime)
      #expect(found == max(0, start - 10))
      #expect(player.currentTime == start && player.seekTarget == nil)
      try await wait { player.previewImage != nil }
      // Up and down are for the menus.
      scan.move(.up, player)
      #expect(player.previewTime == found)
      player.pressPlay()
      #expect(player.previewTime == nil && player.seekTarget == found && player.isPlaying)
      try await wait { player.status == .playing && player.seekTarget == nil }
      #expect(player.currentTime < start)
    }

    @Test func aFilmThatPlaysJumps() async throws {
      let player = Player.undisturbed()
      defer { player.close() }
      player.isMuted = true
      try await player.open(film())
      player.play()
      try await wait { player.currentTime > 0.2 }
      XVPRemoteScan.swipe(300, speed: 4_000, player)
      #expect(player.previewTime == nil && player.seekTarget == nil)
      var scan = XVPRemoteScan()
      scan.move(.left, player)
      #expect(player.previewTime == nil && player.seekTarget == 0)
      player.pressPlay()
      #expect(!player.isPlaying)
    }

    @Test func aFingerGoesFarWhenItIsFast() async throws {
      let hour = 3_600.0
      #expect(XVPRemoteScan.way(1_920, speed: 9_000, length: hour) == hour)
      #expect(XVPRemoteScan.way(-960, speed: 2_000, length: hour) == -hour / 4)
      #expect(abs(XVPRemoteScan.way(1_920, speed: 0, length: hour) - hour / 10) < 1e-6)
      let player = Player.undisturbed()
      defer { player.close() }
      try await player.open(film())
      let length = try #require(player.duration)
      XVPRemoteScan.swipe(960, speed: 4_000, player)
      #expect(abs(try #require(player.previewTime) - length / 2) < 0.01)
      XVPRemoteScan.swipe(960, speed: 1_000, player)
      #expect(abs(try #require(player.previewTime) - length * 5 / 8) < 0.01)
      XVPRemoteScan.swipe(-9_000, speed: 9_000, player)
      #expect(player.previewTime == 0)
    }
  }
#endif
