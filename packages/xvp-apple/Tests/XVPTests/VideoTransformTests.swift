import AVFoundation
import Testing

@testable import XVP

#if os(macOS)
  import AppKit
#else
  import UIKit
#endif

extension CodecTests {
  @Test func invalidVideoFraming() throws {
    for value in [Double.nan, .infinity, -.infinity, -2, 9] {
      #expect(XVPVideoTransform(zoom: value) == nil)
      #expect(XVPVideoTransform(panX: value) == nil)
      #expect(XVPVideoTransform(panY: value) == nil)
    }
    #expect(XVPVideoTransform(zoom: 0.99) == nil)
    #expect(XVPVideoTransform(clockwiseQuarterTurns: -1)?.clockwiseQuarterTurns == 3)
    #expect(XVPVideoTransform(clockwiseQuarterTurns: .min)?.clockwiseQuarterTurns == 0)
  }

  @Test func transformAttachedReader() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: .software)
    try await player.seek(to: 1)
    let renderer = try #require(player.software)
    let worker = renderer.worker
    let surface = SampleView.Surface(frame: CGRect(x: 0, y: 0, width: 320, height: 180))
    #if os(macOS)
      _ = NSApplication.shared
      surface.wantsLayer = true
      #expect(!surface.isFlipped)
      #expect(surface.layer?.isGeometryFlipped == false)
    #endif
    surface.attach(renderer.layer)
    defer { surface.attach(nil) }
    func layoutSurface() {
      #if os(macOS)
        surface.layoutSubtreeIfNeeded()
      #else
        surface.layoutIfNeeded()
      #endif
    }
    let display = renderer.layer
    let session = player.connection
    try await wait(player) { player.progress.videoFrames > 0 }
    let position = player.currentTime
    let frame = try #require(
      XVPVideoTransform(
        clockwiseQuarterTurns: 1, mirrored: true, zoom: 2, panX: -1, panY: 0.5))
    player.videoTransform = frame
    surface.frameVideo(player.videoTransform)
    layoutSurface()
    #expect(display.bounds.size == CGSize(width: 180, height: 320))
    #if os(macOS)
      #expect(display.frame == CGRect(x: -320, y: -135, width: 640, height: 360))
      #expect(
        display.convert(CGPoint(x: 0, y: 320), to: surface.layer) == CGPoint(x: -320, y: 225))
      #expect(
        display.convert(CGPoint(x: 180, y: 320), to: surface.layer) == CGPoint(x: -320, y: -135))
    #else
      #expect(display.frame == CGRect(x: -320, y: -45, width: 640, height: 360))
      #expect(display.convert(CGPoint.zero, to: surface.layer) == CGPoint(x: -320, y: -45))
      #expect(
        display.convert(CGPoint(x: 180, y: 0), to: surface.layer) == CGPoint(x: -320, y: 315))
    #endif
    surface.frame.size = CGSize(width: 200, height: 300)
    layoutSurface()
    #if os(macOS)
      #expect(display.frame == CGRect(x: -200, y: -225, width: 400, height: 600))
    #else
      #expect(display.frame == CGRect(x: -200, y: -75, width: 400, height: 600))
    #endif
    #expect(player.currentTime == position && player.state == .paused)
    player.play()
    try await wait(player) { player.state == .playing && player.currentTime > position + 0.15 }
    player.videoTransform = nil
    surface.frameVideo(nil)
    layoutSurface()
    #expect(display.frame == surface.bounds && display.affineTransform().isIdentity)
    #expect(renderer.worker == worker && player.connection == session)
    #expect(display.superlayer === surface.layer)
  }
}
