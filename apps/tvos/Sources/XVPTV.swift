import AVFoundation
import SwiftUI
import XVP

@main
struct XVPTV: App {
  init() {
    try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
  }

  var body: some Scene {
    WindowGroup { HomeScreen() }
  }
}

extension ShapeStyle where Self == Color {
  /// The color of the brand on a dark background.
  static var brand: Color { Color(red: 103 / 255, green: 249 / 255, blue: 209 / 255) }
  static var deepGreen: Color { Color(red: 16 / 255, green: 46 / 255, blue: 42 / 255) }
}
