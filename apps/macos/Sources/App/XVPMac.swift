import SwiftUI

public struct XVPMac: App {
  public init() {}

  @AppStorage("showMenuBarPlayer") private var showMenuBarPlayer = false

  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate

  public var body: some Scene {
    // ``Windows`` makes the windows of films, because each has the shape of its picture.
    Settings { SettingsView() }
      .commands { PlayerCommands() }
    MenuBarExtra(
      String(localized: .macXvp), systemImage: "play.circle", isInserted: $showMenuBarPlayer
    ) {
      if let session = Windows.shared.front {
        Text(session.menuBarTitle)
        Button(
          String(localized: session.isPlaying ? .macPause : .macPlay),
          systemImage: session.isPlaying ? "pause" : "play"
        ) {
          session.togglePlayback()
        }
        Button(String(localized: .macPlayPrevious), systemImage: "backward.end") {
          session.playPrevious()
        }
        .disabled(!session.queue.hasPrevious)
        Button(String(localized: .macPlayNext), systemImage: "forward.end") { session.playNext() }
          .disabled(!session.queue.hasNext)
        Divider()
        Button(String(localized: .macReturnToWindow), systemImage: "macwindow") {
          session.window?.bringToFront()
        }
      } else {
        Text(.macNoMediaOpen)
        Button(String(localized: .macOpenDialog), systemImage: "folder") {
          Task { await Windows.shared.pickFiles() }
        }
      }
    }
  }
}
