import AVFoundation
import AppKit
import SwiftUI

@testable import XVP

struct Invalid: Error, CustomStringConvertible {
  let description: String
  init(_ message: String) { description = message }
}

func processUsage() throws -> rusage_info_v6 {
  var usage = rusage_info_v6()
  let capacity = MemoryLayout<rusage_info_v6>.size / MemoryLayout<rusage_info_t?>.stride
  let result = withUnsafeMutablePointer(to: &usage) {
    $0.withMemoryRebound(to: rusage_info_t?.self, capacity: capacity) {
      proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0)
    }
  }
  guard result == 0 else { throw Invalid("Process metrics unavailable") }
  return usage
}

private struct Tick: Encodable {
  let second, frames, drops, corrupt, reconnects: Int
  let clock, wall: Double
  let width, height, refresh, thermal: Int
  let cpuNS: UInt64
  var footprint, energyNJ, wakeups: UInt64?
}

private struct Trace: Encodable {
  let configuration: [String]
  var ticks: [Tick] = []
  var stalls: [[Int]] = []
  // Wall, PTS, renderer clock and duration in microseconds, then track
  // (0 PCM, 1 CPU, 2 VideoToolbox), running, buffering, then the current
  // burst and all retained extras as count and bytes for each budget.
  var samples: [[Int]] = []
  var states: [String] = []
  var checks = 0
  var ready = 0.0
  var contrast = 0
  var overflow = false
  var wrongSize = false
}

@main @MainActor
private final class Probe: NSObject, NSApplicationDelegate {
  static func main() {
    let app = NSApplication.shared
    let probe = Probe()
    app.setActivationPolicy(.accessory)
    app.delegate = probe
    withExtendedLifetime(probe) { app.run() }
  }

  func applicationDidFinishLaunching(_ note: Notification) {
    Task { @MainActor in
      do {
        let args = CommandLine.arguments
        if args.count == 4 && ["receiver", "receiver-long"].contains(args[1]) {
          #if compiler(>=6.4)
            if #available(macOS 27, *) {
              try await measureReceiver(
                args[3], route: args[2], sustained: args[1] == "receiver-long")
            } else {
              throw Invalid("Receiver requires macOS 27")
            }
          #else
            throw Invalid("Receiver requires Swift 6.4")
          #endif
        } else if args.count == 4 && ["motion", "sustained"].contains(args[1]) {
          try await motionPlayer(route: args[2], file: args[3], sustained: args[1] == "sustained")
        } else if args.count == 3 && args[1] == "recover" {
          for hardware in [false, true] {
            try await recoverStampedWindow(args[2], hardware: hardware)
          }
          print("XVP recovery passed")
        } else {
          let result = try await run()
          print("XVP Trace " + String(decoding: try JSONEncoder().encode(result), as: UTF8.self))
        }
      } catch {
        print("INVALID \(error)")
      }
      fflush(nil)
      NSApp.terminate(nil)
    }
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

  // Avoid covering a working desktop. Do not retain titles or process details.
  private func idleDisplay(_ screen: NSScreen) -> Bool {
    guard !screen.frame.contains(NSEvent.mouseLocation),
      let id = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
        as? CGDirectDisplayID,
      let rows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]
    else { return false }
    let bounds = CGDisplayBounds(id)
    for row in rows {
      guard let layer = row[kCGWindowLayer as String] as? Int else { return false }
      guard (0...Int(NSWindow.Level.floating.rawValue)).contains(layer) else { continue }
      guard let value = row[kCGWindowBounds as String] as? [String: Any],
        let frame = CGRect(dictionaryRepresentation: value as CFDictionary)
      else { return false }
      if !frame.intersection(bounds).isEmpty { return false }
    }
    return true
  }

  private func run() async throws -> Trace {
    let args = Array(CommandLine.arguments.dropFirst())
    guard args.count == 6, let index = Int(args[0]), NSScreen.screens.indices.contains(index),
      ["side", "resize", "screen", "switch"].contains(args[1]),
      ["cpu", "videotoolbox"].contains(args[2]), ["normal", "reserve"].contains(args[3]),
      ["clean", "stall"].contains(args[4])
    else { throw Invalid("Invalid arguments or missing screen") }
    let display = NSScreen.screens[index]
    let full = args[1] == "screen"
    let switching = args[1] == "switch"
    let other = NSScreen.screens.first { $0 !== display }
    if switching && other == nil { throw Invalid("Second screen unavailable") }
    let live = args[5] == "live"
    let url =
      live
      ? URL(string: "http://127.0.0.1:5185/network/multiplex.ts")!
      : URL(fileURLWithPath: args[5])
    let seconds = live ? 12 : 120
    let size = full ? display.frame.size : NSSize(width: 400, height: 225)
    let stage = NSWindow(
      contentRect: NSRect(origin: .zero, size: size),
      styleMask: full ? .borderless : [.titled, .resizable], backing: .buffered, defer: false)
    let player = XVPPlayer()
    player.isMuted = true
    player.prefersPictureReserve = args[3] == "reserve"
    let visibility = WindowVisibility(requireDisplay: true)
    stage.title = "XVP · Window timing"
    stage.isReleasedWhenClosed = false
    stage.isRestorable = false
    stage.isExcludedFromWindowsMenu = true
    stage.hidesOnDeactivate = false
    stage.level = full ? .normal : .floating
    stage.delegate = visibility
    stage.contentView = NSHostingView(rootView: XVPPlayerView(player, showsControls: false))
    func place(on screen: NSScreen) {
      let rect = screen.visibleFrame
      stage.setFrameTopLeftPoint(NSPoint(x: rect.maxX - 418, y: rect.maxY - 20))
    }
    if full {
      guard idleDisplay(display) else { throw Invalid("Display in use") }
      stage.setFrame(display.frame, display: true)
    } else {
      place(on: display)
    }
    stage.orderFrontRegardless()
    defer {
      SoftwareOutput.observeSubmission = nil
      stage.delegate = nil
      player.close()
      stage.contentView = nil
      stage.close()
    }
    try await visibility.begin(stage)
    var trace = Trace(configuration: Array(args.prefix(5)) + [live ? "live" : "uhd"])
    trace.samples.reserveCapacity(seconds * 140)
    let start = CACurrentMediaTime()
    // A held clock may generate no sample callbacks at all.
    let events = player.events()
    let monitor = Task { @MainActor in
      for await event in events {
        guard !Task.isCancelled else { break }
        if case .state(let state) = event.kind {
          trace.states.append(String(describing: state))
        }
      }
    }
    defer { monitor.cancel() }
    func us(_ time: Double) -> Int { Int(exactly: (time * 1e6).rounded()) ?? Int.min }
    SoftwareOutput.observeSubmission = { [weak player] output, buffer in
      guard output === player?.software else { return }
      guard trace.samples.count < seconds * 165 else {
        trace.overflow = true
        return
      }
      let clock = output.layer.sampleBufferRenderer.timebase
      var track = 0
      if let image = buffer.imageBuffer {
        let size = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image))
        if size != (live ? (1920, 1080) : (3840, 2160)) { trace.wrongSize = true }
        track = output.progress.usesVideoToolbox ? 2 : 1
      }
      trace.samples.append([
        us(CACurrentMediaTime() - start), us(buffer.presentationTimeStamp.seconds),
        us(CMTimebaseGetTime(clock).seconds), us(buffer.duration.seconds), track,
        CMTimebaseGetRate(clock) == 1 ? 1 : 0, output.buffering ? 1 : 0,
        Int(output.reserve.count), Int(output.reserve.used),
        output.reservedSurfaces, Int(output.reserve.heldBytes),
      ])
    }
    var options = XVPOptions()
    options.hardware = args[2] == "videotoolbox"
    do {
      try await player.open(
        url, autoplay: true, decoding: live ? .automatic : .software, options: options)
      guard let output = player.software else { throw Invalid("Unexpected reader") }
      let layer = output.layer
      func wait(for target: Double) async throws {
        let deadline = CACurrentMediaTime() + 7
        while !player.progress.displayReady || player.currentTime < target {
          if full && display.frame.contains(NSEvent.mouseLocation) {
            stage.orderOut(nil)
            throw Invalid("Pointer entered test display")
          }
          if let error = player.error { throw error }
          guard CACurrentMediaTime() < deadline else { throw Invalid("Clock timeout") }
          try await Task.sleep(for: .milliseconds(20))
        }
      }
      try await wait(for: 0.1)
      trace.ready = CACurrentMediaTime() - start
      try visibility.check(stage)
      var expected = display
      for second in 0...seconds {
        try await wait(for: Double(second))
        if second > 0 { try visibility.check(stage) }
        guard stage.screen === expected, layer.superlayer != nil, !layer.isHidden,
          !layer.bounds.isEmpty, player.software === output,
          let stats = await player.statistics(), let frames = stats.videoFrames,
          let drops = stats.droppedFrames, let corrupt = stats.corruptedFrames,
          let view = stage.contentView
        else { throw Invalid("Lost display, layer or metrics") }
        let pixels = view.convertToBacking(view.bounds).size
        if full && pixels != expected.convertRectToBacking(expected.frame).size {
          throw Invalid("Window does not fill screen")
        }
        var tick = Tick(
          second: second, frames: frames, drops: drops, corrupt: corrupt,
          reconnects: stats.reconnectAttempts, clock: output.position,
          wall: CACurrentMediaTime() - start, width: Int(pixels.width), height: Int(pixels.height),
          refresh: expected.maximumFramesPerSecond,
          thermal: ProcessInfo.processInfo.thermalState.rawValue,
          cpuNS: clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID))
        if let usage = try? processUsage() {
          tick.footprint = usage.ri_phys_footprint
          tick.energyNJ = usage.ri_energy_nj
          tick.wakeups = usage.ri_interrupt_wkups
        }
        trace.ticks.append(tick)
        if args[4] == "stall" && (second == 3 || second == 8) {
          let count = trace.samples.count
          let clock = layer.sampleBufferRenderer.timebase
          let before = us(CMTimebaseGetTime(clock).seconds)
          let wall = us(CACurrentMediaTime() - start)
          usleep(187_000)
          trace.stalls.append([
            second, count, wall, us(CACurrentMediaTime() - start),
            before, us(CMTimebaseGetTime(clock).seconds),
          ])
        }
        if args[1] == "resize" && (second == 3 || second == 5) {
          stage.setContentSize(second == 3 ? NSSize(width: 320, height: 180) : size)
        }
        if switching, let other, second == 3 || second == 8 {
          expected = second == 3 ? other : display
          place(on: expected)
        }
        print("XVP tick \(second) frames \(frames) drops \(drops)")
        fflush(nil)
      }
      SoftwareOutput.observeSubmission = nil
      await Task.yield()
      monitor.cancel()
      await monitor.value
      player.pause()
      guard let image = await player.snapshot(maximumSize: 480), image.width == 480,
        image.height == 270
      else {
        throw Invalid("Missing paused picture")
      }
      let bitmap = NSBitmapImageRep(cgImage: image)
      var red = [Int]()
      for y in stride(from: 0, to: image.height, by: 15) {
        for x in stride(from: 0, to: image.width, by: 15) {
          guard let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else {
            throw Invalid("Unreadable snapshot")
          }
          red.append(Int(color.redComponent * 255))
        }
      }
      trace.contrast = (red.max() ?? 0) - (red.min() ?? 0)
      try visibility.check(stage)
      trace.checks = visibility.checks
      try await player.shutdown()
      return trace
    } catch {
      try? await player.shutdown(timeout: .seconds(3))
      throw error
    }
  }
}
