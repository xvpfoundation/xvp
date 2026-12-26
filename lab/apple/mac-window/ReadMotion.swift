// Observe only the window of a newly launched test player. Emit decoded
// indices and aggregate counters, never window titles, images or audio.
import AppKit
import CoreMedia
import ScreenCaptureKit

private func logLine(_ line: String) {
  FileHandle.standardOutput.write(Data((line + "\n").utf8))
}

private final class Marks: NSObject, SCStreamOutput, SCStreamDelegate {
  func stream(_ stream: SCStream, didStopWithError error: any Error) {
    logLine("stopped")
  }

  func stream(
    _ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer,
    of type: SCStreamOutputType
  ) {
    guard type == .screen, let image = sample.imageBuffer,
      CVPixelBufferGetPixelFormatType(image) == kCVPixelFormatType_32BGRA,
      CVPixelBufferLockBaseAddress(image, .readOnly) == kCVReturnSuccess
    else { return }
    defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddress(image) else { return }
    let bytes = base.assumingMemoryBound(to: UInt8.self)
    let w = CVPixelBufferGetWidth(image)
    let h = CVPixelBufferGetHeight(image)
    let stride = CVPixelBufferGetBytesPerRow(image)
    // The test video occupies the width of the window. Search for the
    // horizontal seam around the middle to allow for window decorations.
    let gap = max(1, w * 24 / 640)
    var marks = Set<Int>()
    for y in max(gap, h / 2 - h / 5)..<min(h - gap, h / 2 + h / 5) {
      var word = 0
      for bit in 0..<16 {
        let x = w * (80 + 32 * bit) / 640
        let p = y * stride + x * 4 + 1
        let diff = Int(bytes[p - gap * stride]) - Int(bytes[p + gap * stride])
        guard abs(diff) >= 128 else {
          word = 0
          break
        }
        if diff > 0 { word |= 1 << bit }
      }
      let frame = (word >> 3) & 511
      if word & 0xf007 == 0xb005 && frame < 360 { marks.insert(frame) }
    }
    let frame = marks.count == 1 ? marks.first! : -1
    logLine(
      "frame \(frame) \(sample.presentationTimeStamp.seconds) \(ProcessInfo.processInfo.systemUptime)"
    )
  }
}

@main
private struct ObserveMotion {
  static func main() async throws {
    _ = NSApplication.shared
    guard CommandLine.arguments.count == 2, let pid = Int32(CommandLine.arguments[1]), pid > 1,
      CGPreflightScreenCaptureAccess()
    else {
      logLine("unavailable")
      exit(2)
    }
    let end = ContinuousClock.now + .seconds(10)
    var candidate: SCWindow?
    repeat {
      let list = try await SCShareableContent.excludingDesktopWindows(
        true, onScreenWindowsOnly: true)
      // Exclude the library / launch window. Borderless players can round
      // either dimension down slightly to fit a video aspect ratio.
      let matching = list.windows.filter {
        $0.owningApplication?.processID == pid && $0.windowLayer == 0
          && abs($0.frame.width - 640) <= 8 && abs($0.frame.height - 360) <= 5
      }
      guard matching.count <= 1 else {
        logLine("ambiguous")
        exit(2)
      }
      if let found = matching.first {
        candidate = found
        break
      }
      try await Task.sleep(for: .milliseconds(30))
    } while ContinuousClock.now < end
    guard let window = candidate else {
      logLine("missing")
      exit(2)
    }
    let filter = SCContentFilter(desktopIndependentWindow: window)
    let config = SCStreamConfiguration()
    config.width = Int(window.frame.width)
    config.height = Int(window.frame.height)
    guard config.width <= 4096 && config.height <= 2304 && config.width < config.height * 3 else {
      logLine("size")
      exit(2)
    }
    config.pixelFormat = kCVPixelFormatType_32BGRA
    config.captureResolution = .nominal
    config.showsCursor = false
    config.capturesAudio = false
    config.includeChildWindows = false
    config.ignoreShadowsSingleWindow = true
    config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
    config.queueDepth = 4
    let marks = Marks()
    let stream = SCStream(filter: filter, configuration: config, delegate: marks)
    try stream.addStreamOutput(
      marks, type: .screen, sampleHandlerQueue: DispatchQueue(label: "XVP.marks"))
    logLine("window \(config.width) \(config.height)")
    var scale = mach_timebase_info_data_t()
    guard mach_timebase_info(&scale) == KERN_SUCCESS, scale.denom > 0 else { exit(2) }
    logLine("timebase \(scale.numer) \(scale.denom)")
    try await stream.startCapture()
    for _ in 0..<1500 {
      try await Task.sleep(for: .milliseconds(100))
      if kill(pid, 0) != 0 { break }
      var usage = rusage_info_v6()
      let capacity = MemoryLayout<rusage_info_v6>.size / MemoryLayout<rusage_info_t?>.stride
      let code = withUnsafeMutablePointer(to: &usage) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: capacity) {
          proc_pid_rusage(pid, RUSAGE_INFO_V6, $0)
        }
      }
      if code == 0 {
        logLine(
          "cost \(ProcessInfo.processInfo.systemUptime) \(usage.ri_user_time + usage.ri_system_time) \(usage.ri_energy_nj) \(usage.ri_phys_footprint) \(usage.ri_interrupt_wkups)"
        )
      }
    }
    try? await stream.stopCapture()
  }
}
