import AVFoundation
import SwiftUI
import XVP

private struct PlainVideo: UIViewRepresentable {
  final class Surface: UIView {
    override class var layerClass: AnyClass { AVPlayerLayer.self }
  }
  let player: AVPlayer
  func makeUIView(context: Context) -> Surface {
    let view = Surface()
    (view.layer as? AVPlayerLayer)?.player = player
    return view
  }
  func updateUIView(_ view: Surface, context: Context) {}
}

@main
struct Startup: App {
  @State private var reader = XVPPlayer()
  @State private var plain = AVPlayer()
  @State private var status = "Idle"
  @State private var cores: Double?
  private let path = ProcessInfo.processInfo.environment["XVP_STARTUP_PATH"] ?? "reader"
  private let load = ProcessInfo.processInfo.environment["XVP_STARTUP_LOAD"] == "1"

  var body: some Scene {
    WindowGroup {
      ZStack {
        Color.black
        if path == "plain" {
          PlainVideo(player: plain)
        } else {
          XVPPlayerView(reader, showsControls: false, allowsPictureInPicture: false)
        }
        VStack {
          Button("Begin") { Task { await run() } }
          Text(verbatim: status).accessibilityIdentifier("result")
          if let cores { Text(verbatim: String(cores)).accessibilityIdentifier("cpu") }
          Spacer()
        }.foregroundStyle(.white).padding(.top, 80)
      }.ignoresSafeArea()
    }
  }

  private func run() async {
    guard status == "Idle", let url = Bundle.main.url(forResource: "marker", withExtension: "mp4")
    else { return }
    status = "Armed"
    plain.isMuted = true
    reader.isMuted = true
    try? await Task.sleep(for: .milliseconds(700))
    if load {
      // Busy host work is identical in each arm, outside the main actor.
      for _ in 0..<2 {
        DispatchQueue.global(qos: .userInitiated).async {
          let stop = ProcessInfo.processInfo.systemUptime + 3
          while ProcessInfo.processInfo.systemUptime < stop {}
        }
      }
      try? await Task.sleep(for: .milliseconds(75))
    }
    var options = XVPOptions()
    options.hardware = false
    let cpu = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
    let start = ProcessInfo.processInfo.systemUptime
    if path == "plain" {
      plain.replaceCurrentItem(with: AVPlayerItem(url: url))
      plain.play()
    } else {
      do {
        try await reader.open(
          url, autoplay: true, decoding: path == "native" ? .native : .software, options: options)
        let expected: XVPStatistics.Output = path == "native" ? .native : .sampleBuffers
        guard await reader.statistics()?.output == expected else {
          status = "Wrong output"
          return
        }
      } catch {
        status = "Failed"
        return
      }
    }
    status = String(start)
    try? await Task.sleep(for: .milliseconds(500))
    let used = Double(clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) - cpu) / 1e9
    cores = used / (ProcessInfo.processInfo.systemUptime - start)
  }
}
