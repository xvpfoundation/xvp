import AVFoundation
import SwiftUI
import XVP

@main
struct XVPIOSApp: App {
  @State private var library = Library()
  @State private var downloads = Downloads()

  init() {
    // Films are heard with the ring switch on silent, and go on in the background.
    try? AVAudioSession.sharedInstance().setCategory(
      .playback, mode: .moviePlayback, policy: .longFormVideo)
  }

  var body: some Scene {
    WindowGroup {
      HomeScreen(library: library, downloads: downloads)
        .tint(.brand)
        .preferredColorScheme(.dark)
    }
    // The system starts the app again when it has loaded something.
    .backgroundTask(.urlSession(downloads.sessionIdentifier)) {
      await downloads.handleBackgroundEvents()
    }
  }
}

extension ShapeStyle where Self == Color {
  /// The color of the brand on a dark background.
  static var brand: Color { Color(red: 103 / 255, green: 249 / 255, blue: 209 / 255) }
  /// Text on ``brand``.
  static var deepGreen: Color { Color(red: 16 / 255, green: 46 / 255, blue: 42 / 255) }
}
