// Times the first picture and four jumps of one player in a window of its own, the way an
// application shows a film. `WithXVP` is the same program with XVP in it.
import AVFoundation
import AppKit
import VideoToolbox
#if WITH_XVP
  @testable import XVP
#endif

/// The memory that the system counts for this process.
func footprint() -> UInt64 {
  var info = task_vm_info_data_t()
  var count = mach_msg_type_number_t(
    MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size)
  let capacity = Int(count)
  let result = withUnsafeMutablePointer(to: &info) {
    $0.withMemoryRebound(to: integer_t.self, capacity: capacity) {
      task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
    }
  }
  precondition(result == KERN_SUCCESS)
  return info.phys_footprint
}

/// Reads the number of a picture, which counts quarters of a second.
struct Reader {
  private var session: VTPixelTransferSession?
  private var copy: CVPixelBuffer?

  init() {
    VTPixelTransferSessionCreate(allocator: nil, pixelTransferSessionOut: &session)
    // A picture for the screen can have a layout that no program reads.
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
    CVPixelBufferCreate(nil, 480, 270, format, nil, &copy)
  }

  func number(in picture: CVPixelBuffer) -> Int {
    guard let session, let copy else { fatalError("There is no memory for a picture.") }
    VTPixelTransferSessionTransferImage(session, from: picture, to: copy)
    CVPixelBufferLockBaseAddress(copy, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(copy, .readOnly) }
    let bytes = CVPixelBufferGetBaseAddressOfPlane(copy, 0)!.assumingMemoryBound(to: UInt8.self)
    let stride = CVPixelBufferGetBytesPerRowOfPlane(copy, 0)
    var value = 0
    for bit in 0..<5 {
      var total = 0
      for x in 1...4 {
        for y in 1...4 {
          total += Int(bytes[(2 * y * 270 / 100) * stride + (5 * bit + x) * 480 / 100])
        }
      }
      if total > 96 * 16 { value |= 1 << bit }
    }
    return value
  }
}

@MainActor final class Bench {
  private let reader = Reader()
  private var window: NSWindow?
  #if WITH_XVP
    private let player = Player()
  #else
    private let player = AVPlayer()
    private let layer = AVPlayerLayer()
  #endif

  init() {
    player.isMuted = true
    #if !WITH_XVP
      layer.player = player
      show(layer)
    #endif
  }

  private func show(_ layer: CALayer) {
    let frame = CGRect(x: 100, y: 100, width: 960, height: 540)
    let window = NSWindow(
      contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
    layer.frame = CGRect(origin: .zero, size: frame.size)
    window.contentView?.wantsLayer = true
    window.contentView?.layer?.addSublayer(layer)
    window.orderFrontRegardless()
    self.window = window
  }

  /// Open a source, and come back before its first picture is there. A stream can show that
  /// long before it can play.
  private func open(_ url: URL) async {
    #if WITH_XVP
      Task {
        do { try await player.open(url) } catch {
          print(error)
          exit(1)
        }
      }
      while player.surface == nil { await Task.yield() }
      if let surface = player.surface { show(surface.layer) }
    #else
      player.replaceCurrentItem(with: AVPlayerItem(url: url))
    #endif
  }

  private func seek(to time: Double) async throws {
    #if WITH_XVP
      try await player.seek(to: time)
    #else
      let target = CMTime(seconds: time, preferredTimescale: 1000)
      _ = await player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
    #endif
  }

  /// The picture that is on the screen, which the system tells for both players.
  private func picture() -> CVPixelBuffer? {
    #if WITH_XVP
      guard case .samples(let layer) = player.surface else { return nil }
      return layer.sampleBufferRenderer.displayedPixelBuffer()
    #else
      return layer.displayedPixelBuffer()
    #endif
  }

  func run(_ url: URL) async throws {
    let clock = ContinuousClock()
    var times: [Duration] = []
    for milliseconds in [0, 3375, 1375, 4625, 2125] {
      if milliseconds > 0 { try await Task.sleep(for: .milliseconds(100)) }
      let start = clock.now
      if milliseconds == 0 {
        await open(url)
      } else {
        try await seek(to: Double(milliseconds) / 1000)
      }
      while true {
        if let picture = picture(), reader.number(in: picture) == milliseconds / 250 { break }
        guard clock.now - start < .seconds(10) else {
          print("Nothing at \(milliseconds) ms")
          exit(1)
        }
        try await Task.sleep(for: .milliseconds(1))
      }
      times.append(clock.now - start)
    }
    let numbers = times.map { String(format: "%.3f", $0 / .milliseconds(1)) }
    print(numbers.joined(separator: ","), footprint(), separator: ",")
    exit(0)
  }
}

let argument = CommandLine.arguments[1]
let url = argument.contains("://") ? URL(string: argument)! : URL(filePath: argument)
NSApplication.shared.setActivationPolicy(.accessory)
let bench = Bench()
Task {
  do { try await bench.run(url) } catch {
    print(error)
    exit(1)
  }
}
NSApplication.shared.run()
