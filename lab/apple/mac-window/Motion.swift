import AVFoundation
import AppKit
import SwiftUI

@testable import XVP

/// Present the same small, numbered test movie as the external players.
/// Read commands only from the launching harness, and bound a lost client.
@MainActor
func motionPlayer(route: String, file: String, sustained: Bool) async throws {
  guard ["cpu", "videotoolbox", "avplayer"].contains(route), let screen = NSScreen.screens.first
  else { throw Invalid("Motion route or display unavailable") }
  let url = URL(fileURLWithPath: file)
  let player = XVPPlayer()
  player.isMuted = true
  let native = AVPlayer()
  native.isMuted = true
  native.allowsExternalPlayback = false
  let stage = NSWindow(
    contentRect: NSRect(x: 0, y: 0, width: 640, height: 360),
    styleMask: .borderless, backing: .buffered, defer: false)
  stage.isReleasedWhenClosed = false
  stage.isRestorable = false
  stage.isExcludedFromWindowsMenu = true
  stage.hidesOnDeactivate = false
  let plain = route == "avplayer"
  if plain {
    let view = NSView(frame: stage.contentLayoutRect)
    view.layer = AVPlayerLayer(player: native)
    view.wantsLayer = true
    stage.contentView = view
  } else {
    stage.contentView = NSHostingView(rootView: XVPPlayerView(player, showsControls: false))
  }
  let rect = screen.visibleFrame
  stage.setFrameTopLeftPoint(NSPoint(x: rect.maxX - 658, y: rect.maxY - 20))
  stage.orderFrontRegardless()
  defer {
    native.pause()
    native.replaceCurrentItem(with: nil)
    player.close()
    stage.close()
  }
  let timeout = Task { @MainActor in
    try await Task.sleep(for: .seconds(sustained ? 150 : 45))
    NSApp.terminate(nil)
  }
  defer { timeout.cancel() }
  func log(_ text: String) {
    FileHandle.standardOutput.write(Data(("motion " + text + "\n").utf8))
  }
  log("pid \(getpid())")
  if plain {
    native.replaceCurrentItem(with: AVPlayerItem(url: url))
  } else {
    var options = XVPOptions()
    options.hardware = route == "videotoolbox"
    try await player.open(url, decoding: .software, options: options)
    guard player.usesSoftwareDecoding else { throw Invalid("Missing reader") }
  }
  for try await command in FileHandle.standardInput.bytes.lines {
    if !plain {
      guard player.progress.videoFrames > 0,
        player.progress.usesVideoToolbox == (route == "videotoolbox")
      else { throw Invalid("Unexpected decoder") }
    }
    if command == "quit" {
      log("done")
      return
    }
    if command == "play" {
      if plain { native.play() } else { player.play() }
    } else {
      guard let second = Int(command), (0...5).contains(second) else {
        throw Invalid("Unexpected motion command")
      }
      if plain {
        let target = CMTime(value: Int64(second), timescale: 1)
        guard await native.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero) else {
          throw Invalid("AVPlayer seek cancelled")
        }
      } else {
        try await player.seek(to: Double(second))
      }
    }
    log("accepted \(command)")
  }
}
