#if os(macOS)
  import CoreAudio
  import Foundation

  /// Where the system plays the sound of applications that did not choose a device. It notices
  /// that the device went away, as iOS does. Somebody who chooses another one while the first is
  /// still there hears no pause.
  struct SoundRoute {
    /// What Core Audio says at one moment.
    struct News {
      var device: AudioObjectID?
      /// What a built-in device plays on, such as the loudspeaker or the jack.
      var source: UInt32 = 0
      var devices: Set<AudioObjectID>
    }

    static let jack: UInt32 = 0x6864_706E  // "hdpn"

    private var device: AudioObjectID?
    private var source: UInt32 = 0
    /// The device before this one, and until when its end explains the change.
    private var last: (device: AudioObjectID, until: ContinuousClock.Instant)?

    /// The list of devices and the default change one after the other, in any order.
    mutating func isLost(_ news: News, at now: ContinuousClock.Instant = .now) -> Bool {
      defer { (device, source) = (news.device, news.source) }
      if let device, device != news.device { last = (device, now + .seconds(2)) }
      // The jack of some Macs is no device of its own.
      if device == news.device, source == Self.jack, news.source != Self.jack { return true }
      guard let last, !news.devices.contains(last.device) else { return false }
      self.last = nil
      return now < last.until
    }
  }

  /// Hears when the device goes away that the system plays on, such as headphones. Other
  /// platforms report that by themselves.
  @MainActor final class Headphones {
    private let lost: @MainActor () -> Void
    private var route = SoundRoute()
    private var device = AudioObjectID(kAudioObjectUnknown)
    private var listener: AudioListener?

    init(lost: @escaping @MainActor () -> Void) {
      self.lost = lost
      listener = { [weak self] _, _ in MainActor.assumeIsolated { self?.look() } }
      listen(true, to: Self.output, of: Self.system)
      listen(true, to: Self.devices, of: Self.system)
      look()
    }

    private func look() {
      let next = Self.read(Self.output, of: Self.system)
      if let next, next != device {
        listen(false, to: Self.source, of: device)
        device = next
        listen(true, to: Self.source, of: device)
      }
      // Without a list, nobody knows what is gone.
      guard let devices = try? AudioHardwareSystem.shared.devices.map(\.id) else { return }
      let news = SoundRoute.News(
        device: next == AudioObjectID(kAudioObjectUnknown) ? nil : next,
        source: Self.read(Self.source, of: device) ?? 0, devices: Set(devices))
      if route.isLost(news) { lost() }
    }

    private func listen(
      _ isOn: Bool, to address: AudioObjectPropertyAddress, of object: AudioObjectID
    ) {
      var address = address
      guard let listener, AudioObjectHasProperty(object, &address) else { return }
      if isOn {
        _ = AudioObjectPropertyAddress.listen(object, &address, .main, listener)
      } else {
        _ = AudioObjectPropertyAddress.ignore(object, &address, .main, listener)
      }
    }

    private static let system = AudioObjectID(kAudioObjectSystemObject)
    private static let output = address(kAudioHardwarePropertyDefaultOutputDevice)
    private static let devices = address(kAudioHardwarePropertyDevices)
    private static let source = address(
      kAudioDevicePropertyDataSource, kAudioDevicePropertyScopeOutput)

    private static func address(
      _ selector: AudioObjectPropertySelector,
      _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal
    ) -> AudioObjectPropertyAddress {
      AudioObjectPropertyAddress(
        mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
    }

    /// All that is asked here is a number of 32 bits.
    private static func read(
      _ address: AudioObjectPropertyAddress, of object: AudioObjectID
    ) -> UInt32? {
      var address = address
      var value: UInt32 = 0
      var size = UInt32(MemoryLayout<UInt32>.size)
      guard AudioObjectHasProperty(object, &address) else { return nil }
      let status = AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value)
      return status == noErr ? value : nil
    }

    isolated deinit {
      listen(false, to: Self.output, of: Self.system)
      listen(false, to: Self.devices, of: Self.system)
      listen(false, to: Self.source, of: device)
    }
  }
#endif
