import AVFoundation
import Testing

/// Validate the simulator's audio clock once before either suite opens XVP.
/// Never overlap the probe with a player or count its startup as XVP latency.
@MainActor
enum SimulatorAudio {
  private static let check = Task {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let start = ContinuousClock.now
    let audio = try AVAudioPlayer(contentsOf: clip)
    audio.volume = 0
    defer { audio.stop() }
    try #require(audio.prepareToPlay(), "Simulator Core Audio preparation failed")
    try #require(audio.play(), "Simulator Core Audio startup failed")
    let deadline = ContinuousClock.now + .seconds(3)
    while audio.currentTime < 0.1 && ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(25))
    }
    print("Simulator Core Audio preflight took \(start.duration(to: .now))")
    try #require(audio.currentTime >= 0.1, "Simulator audio clock failed before XVP started")
  }

  static func prepare() async throws {
    #if targetEnvironment(simulator)
      if ProcessInfo.processInfo.environment["XVP_AUDIO_PROBE"] == "1" {
        try await check.value
      }
    #endif
  }
}
