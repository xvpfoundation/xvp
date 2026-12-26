import SwiftUI

@main
struct XVPMac: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

  var body: some Scene {
    // ``Windows`` makes the windows of films, because each has the shape of its picture.
    Settings { SettingsView() }
      .commands { PlayerCommands() }
  }
}
