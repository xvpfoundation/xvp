#if os(macOS)
  import CoreAudio
  import Foundation
  import Testing

  @testable import XVP

  /// 1 is the loudspeaker of the Mac, 2 the headphones and 3 a television.
  struct HeadphonesTests {
    /// Returns which news, counted from 0, say that the sound lost its device.
    private func losses(_ news: [(time: Double, news: SoundRoute.News)]) -> [Int] {
      let start = ContinuousClock.now
      var route = SoundRoute()
      return news.indices.filter {
        route.isLost(news[$0].news, at: start + .seconds(news[$0].time))
      }
    }

    @Test func theRoomShouldNotHearWhatWasInTheHeadphones() {
      // The list of devices changes first, or the default does.
      #expect(
        losses([
          (0, .init(device: 2, devices: [1, 2])), (9, .init(device: 2, devices: [1])),
          (9.1, .init(device: 1, devices: [1])), (9.2, .init(device: 1, devices: [1])),
        ]) == [2])
      #expect(
        losses([
          (0, .init(device: 2, devices: [1, 2, 3])), (9, .init(device: 3, devices: [1, 2, 3])),
          (9.4, .init(device: 3, devices: [1, 3])),
        ]) == [2])
    }

    @Test func aJackThatIsNoDeviceOfItsOwnCountsToo() {
      #expect(
        losses([
          (0, .init(device: 1, source: SoundRoute.jack, devices: [1])),
          (5, .init(device: 1, source: 0x6973_706B, devices: [1])),
        ]) == [1])
    }

    @Test func aChoiceDoesNotStopTheFilm() {
      // Somebody puts the headphones away a minute later.
      #expect(
        losses([
          (0, .init(device: 2, devices: [1, 2])), (9, .init(device: 1, devices: [1, 2])),
          (69, .init(device: 1, devices: [1])),
        ]).isEmpty)
    }

    @Test func otherDevicesDoNotStopTheFilm() {
      #expect(
        losses([
          (0, .init(device: 1, devices: [1])), (1, .init(device: 1, devices: [1, 2])),
          (1.1, .init(device: 2, devices: [1, 2])), (5, .init(device: 2, devices: [1, 2, 3])),
          (6, .init(device: 2, devices: [1, 2])),
        ]).isEmpty)
    }

    /// Core Audio only forgets a listener if it gets the same one again.
    @Test @MainActor func aListenerThatIsRemovedHearsNothing() async throws {
      // This belongs to the process and changes no sound.
      let system = AudioObjectID(kAudioObjectSystemObject)
      var address = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyPowerHint, mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain)
      final class Ear {
        var count = 0
        var listener: AudioListener?
      }
      func change(to value: AudioHardwarePowerHint) async throws {
        var value = value.rawValue
        let size = UInt32(MemoryLayout.size(ofValue: value))
        #expect(AudioObjectSetPropertyData(system, &address, 0, nil, size, &value) == noErr)
        try await Task.sleep(for: .milliseconds(200))
      }
      let ear = Ear()
      ear.listener = { [weak ear] _, _ in MainActor.assumeIsolated { ear?.count += 1 } }
      let listener = try #require(ear.listener)
      #expect(AudioObjectPropertyAddress.listen(system, &address, .main, listener) == noErr)
      try await change(to: .favorSavingPower)
      let heard = ear.count
      #expect(heard > 0)
      #expect(AudioObjectPropertyAddress.ignore(system, &address, .main, listener) == noErr)
      try await change(to: .none)
      #expect(ear.count == heard)
    }
  }
#endif
