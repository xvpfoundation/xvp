import AVFoundation
import Metal

@testable import XVP

@MainActor final class Storm {
  struct Action: Codable {
    let at: Int
    let choice: String
    let place: Double
  }

  struct Trace: Encodable {
    var pictures: [[Double?]] = []
    var moments: [Moment] = []
    var errors: [String] = []
    var actions: [Action] = []
    var ended = false
    var last: Int?
    var liveProgress = 0.0
  }

  struct Moment: Encodable {
    let at: Int
    let time: Double
    let state: String
    let ahead: Double
    let rate: Double
  }

  private let film = XVPFilm()
  private var player: Player { film.player }
  private let reader = NumberReader()
  private let stage = CALayer()

  /// The window server can stop refreshing a covered window. Draw the same layer
  /// offscreen at the refresh rate of a display, as the Apple SDK tests do.
  private func display() throws -> Task<Void, Never> {
    let descriptor = MTLTextureDescriptor.texture2DDescriptor(
      pixelFormat: .bgra8Unorm, width: 640, height: 360, mipmapped: false)
    descriptor.usage = [.renderTarget, .shaderRead]
    guard let target = MTLCreateSystemDefaultDevice()?.makeTexture(descriptor: descriptor)
    else { throw Failure.noPicture }
    let renderer = CARenderer(mtlTexture: target)
    stage.frame = CGRect(x: 0, y: 0, width: 640, height: 360)
    renderer.layer = stage
    renderer.bounds = stage.bounds
    return Task {
      defer { renderer.layer = nil }
      var next = 0
      while !Task.isCancelled {
        if film.layer.superlayer == nil {
          film.layer.frame = stage.bounds
          stage.addSublayer(film.layer)
        }
        CATransaction.flush()
        renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        renderer.addUpdate(renderer.bounds)
        renderer.render()
        renderer.endFrame()
        // Read the picture and the clock on the same display refresh.
        if now >= next {
          note()
          next = now + 60
        }
        try? await Task.sleep(for: .milliseconds(16))
      }
    }
  }

  private let start = ContinuousClock.now
  private var now: Int { Int((ContinuousClock.now - start) / .milliseconds(1)) }
  private var trace = Trace()

  private func note() {
    let at = now
    let position = player.currentTime
    let ahead = player.bufferedRanges.first { $0.contains(position) }.map {
      $0.upperBound - position
    }
    let state = player.seekTarget == nil ? String(describing: player.status) : "seeking"
    trace.moments.append(
      Moment(at: at, time: position, state: state, ahead: ahead ?? 0, rate: player.rate))
    guard player.seekTarget == nil, player.status == .playing || player.status == .paused,
      let picture = film.picture
    else { return }
    let number = reader.stormNumber(in: picture)
    let zero = player.timeline?.startDate.map { $0.timeIntervalSince1970 * 1000 }
    trace.pictures.append([Double(at), player.currentTime, number.map(Double.init), zero, position])
  }

  private func act(_ action: Action) {
    trace.actions.append(Action(at: now, choice: action.choice, place: action.place))
    switch action.choice {
    case "pause": player.pause()
    case "speed": player.rate = [0.5, 1.25, 1.5, 2][Int(action.place * 4)]
    case "seek":
      if let range = player.timeline?.seekableRange {
        let target = range.lowerBound + (range.upperBound - range.lowerBound) * action.place
        player.seek(to: target)
      }
    case "quality":
      let tracks = player.videoTracks
      if !tracks.isEmpty {
        player.selectedVideoTrack = tracks[Int(action.place * Double(tracks.count))]
      }
    case "automatic": player.selectedVideoTrack = nil
    case "live": player.seekToLive()
    default: player.play()
    }
  }

  // Keep checking the screen while the final seek is pending, too.
  private func finish(seconds: Double) {
    player.rate = 1
    player.selectedVideoTrack = nil
    if seconds == 0 { player.seekToLive() } else { player.seek(to: seconds - 5) }
    player.play()
  }

  func run() async throws -> Trace {
    let arguments = CommandLine.arguments
    guard arguments.count == 6, let base = URL(string: arguments[2]),
      let seconds = Double(arguments[4])
    else { throw Failure.usage }
    let live = seconds == 0
    var actions = try JSONDecoder().decode([Action].self, from: Data(arguments[5].utf8))[...]
    let refresh = try display()
    defer { refresh.cancel() }
    _ = try await URLSession.shared.data(from: base.appending(path: "viewer/begins"))
    let opening = Task {
      try await player.open(base.appending(path: arguments[3]), autoplay: true)
    }
    defer {
      opening.cancel()
      player.close()
    }
    var calm: Int?
    var finishing = false
    var from: Double?
    while now < (calm.map { $0 + 25_000 } ?? 45_000) {
      if case .failed(let error) = player.status {
        trace.errors.append(String(describing: error))
        break
      }
      if calm != nil {
        if !finishing, player.timeline != nil {
          finish(seconds: seconds)
          finishing = true
        } else if live, player.seekTarget == nil, player.status == .playing {
          let current = player.currentTime
          if from == nil { from = current }
          trace.liveProgress = current - (from ?? current)
          if trace.liveProgress > 1.5 { break }
        } else if !live, player.status == .ended {
          trace.ended = true
          break
        }
      } else if let action = actions.first, now >= action.at {
        act(action)
        actions.removeFirst()
      } else if actions.isEmpty && now >= 12_000 {
        _ = try await URLSession.shared.data(from: base.appending(path: "viewer/waits"))
        calm = now
      }
      try await Task.sleep(for: .milliseconds(60))
    }
    trace.last = film.picture.flatMap(reader.stormNumber)
    return trace
  }
}
