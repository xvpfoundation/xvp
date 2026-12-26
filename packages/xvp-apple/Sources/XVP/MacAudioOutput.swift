#if os(macOS)
  import AVFoundation
  import CoreAudio
  import Foundation

  /// Swift makes a new block of a closure for each call, and then Core Audio does not find the
  /// one to remove. With these types it gets the same block both times.
  typealias AudioListener =
    @convention(block) (UInt32, UnsafePointer<AudioObjectPropertyAddress>) -> Void

  extension AudioObjectPropertyAddress {
    typealias Change =
      @convention(c) (
        AudioObjectID, UnsafePointer<AudioObjectPropertyAddress>, DispatchQueue?,
        @escaping AudioListener
      ) -> OSStatus
    static let listen: Change = AudioObjectAddPropertyListenerBlock
    static let ignore: Change = AudioObjectRemovePropertyListenerBlock
  }

  /// A snapshot of one available output. Keep device names and identifiers local.
  public struct XVPMacAudioOutput: Sendable, Equatable, Identifiable {
    /// Why the player cannot use a device.
    public enum Failure: Error {
      /// The device is gone, or the system cannot say when it goes away.
      case unavailable
    }

    /// The name that the system shows for the device.
    public let name: String
    /// Whether the system played on this device when the list was made.
    public let isSystemDefault: Bool
    let uid: String
    let object: AudioObjectID

    /// Tells apart two devices with the same name. It stays the same when a device comes back.
    public var id: String { uid }

    /// Refresh when showing the output menu. Ignore devices removed during discovery.
    @available(macOS 15, *)
    @concurrent public static func choices() async throws -> [Self] {
      try Task.checkCancellation()
      let system = AudioHardwareSystem.shared
      let current = try system.defaultOutputDevice?.id
      return try system.devices.compactMap { device in
        guard let uid = try? device.uid, !uid.isEmpty, let name = try? device.name,
          (try? device.isHidden) == false, (try? device.isAlive) == true,
          (try? device.streams.contains { try $0.direction == .output }) == true
        else { return nil }
        return Self(name: name, isSystemDefault: current == device.id, uid: uid, object: device.id)
      }
    }

    @available(macOS 15, *)
    fileprivate var isThere: Bool {
      get async {
        let choices = try? await Self.choices()
        return choices?.contains { $0.object == object && $0.uid == uid } == true
      }
    }
  }

  /// Register before the final availability check to cover unplug during selection.
  @MainActor final class MacAudioWatch {
    let output: XVPMacAudioOutput?
    private let object: AudioObjectID
    private var listener: AudioListener?
    private var address = AudioObjectPropertyAddress(
      mSelector: kAudioDevicePropertyDeviceIsAlive, mScope: kAudioObjectPropertyScopeGlobal,
      mElement: kAudioObjectPropertyElementMain)
    private(set) var changedDuringSelection = false

    init(
      _ output: XVPMacAudioOutput?,
      changed: @escaping @MainActor @Sendable (MacAudioWatch) async -> Void
    ) throws {
      self.output = output
      object = output?.object ?? AudioObjectID(kAudioObjectSystemObject)
      if output == nil { address.mSelector = kAudioHardwarePropertyDefaultOutputDevice }
      let listener: AudioListener = { [weak self] _, _ in
        Task { @MainActor [weak self] in
          guard let self else { return }
          self.changedDuringSelection = true
          await changed(self)
        }
      }
      guard AudioObjectPropertyAddress.listen(object, &address, .main, listener) == noErr
      else { throw XVPMacAudioOutput.Failure.unavailable }
      self.listener = listener
    }

    /// Watch a device that is there. `lost` hears when it goes away.
    @available(macOS 15, *)
    static func start(
      _ device: XVPMacAudioOutput, lost: @escaping @MainActor @Sendable (MacAudioWatch) -> Void
    ) async throws -> MacAudioWatch {
      let watch = try MacAudioWatch(device) { active in
        if await !device.isThere { lost(active) }
      }
      guard await device.isThere, !watch.changedDuringSelection else {
        try Task.checkCancellation()
        throw XVPMacAudioOutput.Failure.unavailable
      }
      return watch
    }

    // AVSampleBufferAudioRenderer starts with a nil UID, but assigning nil
    // after an explicit selection raises NSInvalidArgumentException. Track
    // the default only for a renderer whose original selection was replaced.
    @available(macOS 15, *)
    static func followDefault(_ renderer: AVSampleBufferAudioRenderer) throws -> MacAudioWatch {
      let watch = try MacAudioWatch(nil) { [weak renderer] _ in
        if let renderer { try? restoreDefault(renderer) }
      }
      try restoreDefault(renderer)
      return watch
    }

    @available(macOS 15, *)
    private static func restoreDefault(_ renderer: AVSampleBufferAudioRenderer) throws {
      guard let uid = try AudioHardwareSystem.shared.defaultOutputDevice?.uid, !uid.isEmpty else {
        throw XVPMacAudioOutput.Failure.unavailable
      }
      if renderer.audioOutputDeviceUniqueID != uid { renderer.audioOutputDeviceUniqueID = uid }
    }

    isolated deinit {
      if let listener {
        _ = AudioObjectPropertyAddress.ignore(object, &address, .main, listener)
      }
    }
  }

  /// Invalidate a user measurement when the default route changes. Explicit
  /// output changes and selected-device loss are handled by XVPPlayer.
  @MainActor final class RouteCalibration {
    let seconds: TimeInterval
    private var watch: MacAudioWatch?

    init(_ seconds: TimeInterval, player: XVPPlayer) throws {
      self.seconds = seconds
      if player.selectedAudioOutput == nil {
        watch = try MacAudioWatch(nil) { [weak player, weak self] _ in
          if let self { player?.invalidateCalibration(self) }
        }
      }
    }
  }
#endif
