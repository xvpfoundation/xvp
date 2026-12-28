// Measures what a viewer of a film notices, with XVP or with AVPlayer, in a window of its own.
// `mac-films.mjs` makes the films, runs this and compares the results.
import AVFoundation
import AppKit

/// Every film has so many pictures per second, each with its number in it.
let picturesPerSecond = 60.0

/// What this process took from the system so far.
struct Cost {
  let cpu: Double
  let energy: Double
  let footprint: Double

  init() {
    var usage = rusage_info_v6()
    withUnsafeMutablePointer(to: &usage) {
      $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
        _ = proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0)
      }
    }
    var base = mach_timebase_info_data_t()
    mach_timebase_info(&base)
    let time = Double(usage.ri_user_time + usage.ri_system_time)
    cpu = time * Double(base.numer) / Double(base.denom) / 1e6
    energy = Double(usage.ri_energy_nj) / 1e6
    footprint = Double(usage.ri_phys_footprint) / 1e6
  }
}

@MainActor final class Bench {
  private let film: any Film
  private let reader = NumberReader()
  private let window = NSWindow(
    contentRect: CGRect(x: 100, y: 100, width: 960, height: 540), styleMask: .borderless,
    backing: .buffered, defer: false)
  private let clock = ContinuousClock()

  init(_ film: any Film) { self.film = film }

  private var number: Int? { film.picture.map(reader.number) }

  private func since(_ start: ContinuousClock.Instant) -> Double {
    (clock.now - start) / .milliseconds(1)
  }

  /// Open a film and wait for its first picture. Says how long that took.
  func open(_ url: URL) async throws -> Double {
    let start = clock.now
    let opening = Task { try await film.open(url) }
    while film.layer.superlayer == nil {
      await Task.yield()
      show()
    }
    while number == nil {
      guard since(start) < 10_000 else { throw Failure.noPicture }
      try await Task.sleep(for: .milliseconds(1))
      // The layer can be another one by now.
      show()
    }
    let time = since(start)
    try await opening.value
    return time
  }

  private func show() {
    let layer = film.layer
    guard layer.superlayer == nil, let view = window.contentView else { return }
    layer.frame = view.bounds
    view.wantsLayer = true
    view.layer?.addSublayer(layer)
    window.orderFrontRegardless()
  }

  struct Jump: Encodable {
    /// Until the picture is on the screen, and until the player says so.
    var picture = 0.0
    var landed = 0.0
    /// How far pictures on the way are from both places. Nobody sees a few of them, but they
    /// can be from seconds later.
    var wrong: [Int] = []
  }

  /// Go to a picture, or this part of its length further. A film that plays goes on there,
  /// however late its first picture is.
  func jump(to target: Int, part: Double = 0.5, isPlaying: Bool) async throws -> Jump {
    let start = clock.now
    let first = number ?? 0
    var last = first
    var result = Jump()
    let landing = Task {
      try await film.seek(to: (Double(target) + part) / picturesPerSecond)
      return since(start)
    }
    while true {
      let number = number ?? last
      // Until the player hears of it, the film goes on at the old place as well.
      let passed = isPlaying ? Int(since(start) / 1_000 * picturesPerSecond) + 4 : 0
      if (target...target + passed).contains(number) { break }
      if number != last, !(first...first + passed).contains(number) {
        result.wrong.append(min(abs(number - first), abs(number - target)))
      }
      last = number
      guard since(start) < 5_000 else { throw Failure.noPicture }
      try await Task.sleep(for: .milliseconds(1))
    }
    result.picture = since(start)
    result.landed = try await landing.value
    return result
  }

  struct Drag: Encodable {
    /// How many pictures came on the screen, and how far they were behind the finger.
    var pictures = 0
    var behind = 0.0
  }

  /// Follow a finger that moves through six seconds of the film in one and a half.
  func drag(chases: Bool) async throws -> Drag {
    let begin = clock.now
    var (target, asked, last) = (0.0, 0.0, number ?? 0)
    var isBusy = false
    var result = Drag()
    var distances: [Double] = []
    while since(begin) < 1_500 {
      let now = since(begin)
      if now - asked >= 33, !isBusy {
        asked = now
        target = 0.2 + 5.6 * now / 1_500
        let to = target
        isBusy = chases
        Task {
          try? await film.seek(to: to)
          isBusy = false
        }
      }
      if let number, number != last {
        last = number
        result.pictures += 1
      }
      let finger = 0.2 + 5.6 * now / 1_500
      distances.append(finger - Double(last) / picturesPerSecond)
      try await Task.sleep(for: .milliseconds(1))
    }
    result.behind = distances.sorted()[distances.count / 2]
    return result
  }

  struct Playing: Encodable {
    /// Milliseconds and millijoules of this process for each second.
    var cpu = 0.0
    var energy = 0.0
    var footprint = 0.0
    var pictures: Int?
    var dropped: Int?
  }

  func play(at rate: Double, seconds: Double) async throws -> Playing {
    film.play(at: rate)
    try await Task.sleep(for: .seconds(1))
    let (before, counted) = (Cost(), await film.counts())
    try await Task.sleep(for: .seconds(seconds))
    let (after, counts) = (Cost(), await film.counts())
    var result = Playing(
      cpu: (after.cpu - before.cpu) / seconds, energy: (after.energy - before.energy) / seconds,
      footprint: after.footprint)
    if let counted, let counts {
      result.pictures = counts.all - counted.all
      result.dropped = counts.dropped - counted.dropped
    }
    return result
  }
}

enum Failure: Error { case noPicture, usage }

/// Targets all over the first minute, near and far, forward and back.
let targets = (1...20).map { ($0 * 1_327 + 211) % 3_500 }

@MainActor func measure() async throws -> any Encodable {
  let arguments = CommandLine.arguments.dropFirst()
  if arguments.first == "storm" { return try await Storm().run() }
  guard arguments.count >= 3, let mode = arguments.dropFirst(2).first else { throw Failure.usage }
  let film: any Film = arguments.first == "avplayer" ? SystemFilm() : XVPFilm()
  let url = URL(filePath: arguments.dropFirst().first!)
  let value = arguments.dropFirst(3).first.flatMap(Double.init)
  let bench = Bench(film)
  if mode == "start", let value { try await Task.sleep(for: .milliseconds(value)) }
  let start = try await bench.open(url)
  switch mode {
  case "start": return ["picture": start]
  case "seeks", "jumps":
    let isPlaying = mode == "jumps"
    if isPlaying { film.play(at: 1) }
    var jumps: [Bench.Jump] = []
    for target in targets {
      try await Task.sleep(for: .milliseconds(isPlaying ? 700 : 150))
      jumps.append(try await bench.jump(to: target, part: value ?? 0.5, isPlaying: isPlaying))
    }
    return jumps
  case "drag":
    try await Task.sleep(for: .milliseconds(300))
    return try await bench.drag(chases: film is SystemFilm)
  case "play": return try await bench.play(at: value ?? 1, seconds: 60 / (value ?? 1) - 5)
  case "memory":
    for target in targets { _ = try await bench.jump(to: target, isPlaying: false) }
    film.play(at: 1)
    try await Task.sleep(for: .seconds(5))
    return ["footprint": Cost().footprint]
  default: throw Failure.usage
  }
}

NSApplication.shared.setActivationPolicy(.accessory)
Task {
  do {
    let result = try await measure()
    print(String(decoding: try JSONEncoder().encode(result), as: UTF8.self))
    exit(0)
  } catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
  }
}
NSApplication.shared.run()
