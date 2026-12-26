import AVFoundation

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

/// What the system does to every player of an application.
enum SystemEvent: Sendable, Equatable {
  /// Something else needs the sound, such as a call.
  case interrupted
  case interruptionEnded(mayResume: Bool)
  /// The headphones are gone. Nobody wants the film on the loudspeaker instead.
  case outputLost
  /// The sound goes somewhere else. This names the receiver if that is over AirPlay.
  case outputChanged(airPlay: String?)
  /// The audio system started again and forgot everything.
  case outputReset
  case enteredBackground, leftBackground
  /// The system runs short of memory, or no longer does.
  case memoryChanged(isScarce: Bool)
  /// Another display is there, or a television went to another mode.
  case displayChanged(showsHighDynamicRange: Bool)
}

/// Listens to the system for as long as it exists.
@MainActor final class SystemEvents {
  private let observers: [(NotificationCenter, any NSObjectProtocol)]
  #if os(macOS)
    private let headphones: Headphones
    private let pressure: any DispatchSourceMemoryPressure
  #endif

  /// The AirPlay receiver that has the sound now. That can be a television or a speaker.
  nonisolated static var airPlay: String? {
    #if os(iOS)
      let outputs = AVAudioSession.sharedInstance().currentRoute.outputs
      return outputs.first { $0.portType == .airPlay }?.uid
    #else
      return nil
    #endif
  }

  init(_ report: @escaping @MainActor (SystemEvent) -> Void) {
    var observers: [(NotificationCenter, any NSObjectProtocol)] = []
    func listen(
      to name: Notification.Name, in center: NotificationCenter = .default,
      _ event: @escaping @Sendable (Notification) -> SystemEvent?
    ) {
      let observer = center.addObserver(forName: name, object: nil, queue: .main) { note in
        guard let event = event(note) else { return }
        MainActor.assumeIsolated { report(event) }
      }
      observers.append((center, observer))
    }
    let display = NotificationCenter.default.addObserver(
      forName: AVPlayer.eligibleForHDRPlaybackDidChangeNotification, object: nil, queue: nil
    ) { _ in
      Task {
        let showsHighDynamicRange = HighDynamicRange.look()
        await report(.displayChanged(showsHighDynamicRange: showsHighDynamicRange))
      }
    }
    observers.append((.default, display))
    #if os(macOS)
      let workspace = NSWorkspace.shared.notificationCenter
      listen(to: NSWorkspace.willSleepNotification, in: workspace) { _ in .interrupted }
      listen(to: NSWorkspace.didWakeNotification, in: workspace) { _ in
        .interruptionEnded(mayResume: false)
      }
      headphones = Headphones { report(.outputLost) }
      pressure = DispatchSource.makeMemoryPressureSource(
        eventMask: [.normal, .warning, .critical], queue: .main)
      pressure.setEventHandler { [pressure] in
        let isScarce = pressure.data != .normal
        MainActor.assumeIsolated { report(.memoryChanged(isScarce: isScarce)) }
      }
      pressure.activate()
    #else
      // Nobody says when it is over. The next warning can end the application, so a source
      // that heard one gets by with little until it closes.
      listen(to: UIApplication.didReceiveMemoryWarningNotification) { _ in
        .memoryChanged(isScarce: true)
      }
      listen(to: UIApplication.didEnterBackgroundNotification) { _ in .enteredBackground }
      listen(to: UIApplication.willEnterForegroundNotification) { _ in .leftBackground }
      listen(to: AVAudioSession.mediaServicesWereResetNotification) { _ in .outputReset }
      listen(to: AVAudioSession.interruptionNotification) { note in
        let type = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
          .flatMap(AVAudioSession.InterruptionType.init)
        let options = AVAudioSession.InterruptionOptions(
          rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
        return switch type {
        case .began: .interrupted
        case .ended: .interruptionEnded(mayResume: options.contains(.shouldResume))
        default: nil
        }
      }
      listen(to: AVAudioSession.routeChangeNotification) { note in
        let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
        return reason == AVAudioSession.RouteChangeReason.oldDeviceUnavailable.rawValue
          ? .outputLost : nil
      }
      #if os(iOS)
        listen(to: AVAudioSession.routeChangeNotification) { _ in
          .outputChanged(airPlay: Self.airPlay)
        }
      #endif
    #endif
    self.observers = observers
  }

  isolated deinit {
    for (center, observer) in observers { center.removeObserver(observer) }
    #if os(macOS)
      pressure.cancel()
    #endif
  }
}
