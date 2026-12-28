import SwiftUI

public struct XVPMac: App {
  public init() {}

  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

  public var body: some Scene {
    // ``Windows`` makes the windows of films, because each has the shape of its picture.
    Settings { SettingsView() }
      .commands { PlayerCommands() }
  }
}
