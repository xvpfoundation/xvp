import Metal
import QuartzCore
import Testing

@testable import XVP

/// Draws the layer of a player 60 times a second, away from any screen.
///
/// A layer decodes for a screen only if something draws it. A window needs a display that
/// is on and unlocked, and a test on a simulator has none at all. The system draws a window
/// on a thread of its own, and so does this. The main thread belongs to all tests together,
/// and a picture that is drawn too late counts as dropped.
@MainActor final class Theater {
  private let stage = CALayer()
  private let screen: Screen

  init(_ player: Player) throws {
    let layer = try #require(player.surface?.layer, "No layer")
    stage.frame = CGRect(x: 0, y: 0, width: 320, height: 180)
    layer.frame = stage.frame
    stage.addSublayer(layer)
    screen = try Screen(stage)
    CATransaction.flush()
  }

  func close() { screen.close() }

  /// Everything here happens on its queue.
  private final class Screen: @unchecked Sendable {
    private let queue = DispatchQueue(label: "app.xvp.theater", qos: .userInteractive)
    private let renderer: CARenderer
    private let timer: any DispatchSourceTimer

    @MainActor init(_ stage: CALayer) throws {
      let size = MTLTextureDescriptor.texture2DDescriptor(
        pixelFormat: .bgra8Unorm, width: 320, height: 180, mipmapped: false)
      size.usage = [.renderTarget, .shaderRead]
      let device = try #require(MTLCreateSystemDefaultDevice(), "No graphics")
      let texture = try #require(device.makeTexture(descriptor: size))
      renderer = CARenderer(mtlTexture: texture)
      renderer.layer = stage
      renderer.bounds = stage.frame
      timer = DispatchSource.makeTimerSource(flags: .strict, queue: queue)
      timer.schedule(deadline: .now(), repeating: .milliseconds(16), leeway: .nanoseconds(0))
      timer.setEventHandler { @Sendable [weak self] in self?.draw() }
      timer.resume()
    }

    private func draw() {
      CATransaction.flush()
      renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
      renderer.addUpdate(renderer.bounds)
      renderer.render()
      renderer.endFrame()
    }

    func close() {
      timer.cancel()
      queue.sync { renderer.layer = nil }
    }
  }
}
