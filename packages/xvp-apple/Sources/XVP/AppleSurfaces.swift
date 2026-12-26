import AVKit
import SwiftUI

#if os(macOS)
  struct NativeView: NSViewRepresentable {
    let player: XVPPlayer
    let gravity: AVLayerVideoGravity
    let showsControls: Bool
    let allowsPictureInPicture: Bool

    func makeNSView(context: Context) -> AVPlayerView { AVPlayerView() }

    func updateNSView(_ view: AVPlayerView, context: Context) {
      if view.player !== player.output { view.player = player.output }
      if view.videoGravity != gravity { view.videoGravity = gravity }
      let style: AVPlayerViewControlsStyle = showsControls ? .floating : .none
      if view.controlsStyle != style { view.controlsStyle = style }
      if view.allowsPictureInPicturePlayback != allowsPictureInPicture {
        view.allowsPictureInPicturePlayback = allowsPictureInPicture
      }
    }

    static func dismantleNSView(_ view: AVPlayerView, coordinator: ()) {
      view.player = nil
    }
  }

  /// Keep the decoder's display layer alive across window resizes and view replacement.
  struct SampleView: NSViewRepresentable {
    let layer: CALayer

    fileprivate var framing: XVPVideoTransform?
    var gravity: AVLayerVideoGravity?

    final class Surface: NSView {
      private var attachment = Attachment()
      private weak var previousHost: Surface?
      private weak var nextHost: Surface?
      private var mounted: Bool { window != nil }

      override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil { attach(attachment.display) }
      }

      override func layout() {
        super.layout()
        if window != nil, let display = attachment.display, display.superlayer == nil {
          attach(display)
        }
        if let layer { attachment.layout(in: layer) }
      }
    }

    func makeNSView(context: Context) -> Surface {
      let view = Surface()
      view.wantsLayer = true
      view.layer?.backgroundColor = NSColor.black.cgColor
      view.layer?.masksToBounds = true
      return view
    }

    func updateNSView(_ view: Surface, context: Context) {
      view.frameVideo(framing)
      if let gravity { layer.scale(gravity) }
      view.attach(layer)
    }

    static func dismantleNSView(_ view: Surface, coordinator: ()) { view.attach(nil) }
  }
#else
  struct NativeView: UIViewControllerRepresentable {
    #if os(tvOS)
      @Environment(\.xvpMatchesTVDisplay) private var matchesDisplay
    #endif
    let player: XVPPlayer
    let gravity: AVLayerVideoGravity
    let showsControls: Bool
    let allowsPictureInPicture: Bool

    func makeUIViewController(context: Context) -> AVPlayerViewController {
      let controller = AVPlayerViewController()
      #if os(tvOS)
        // Set this before the first player item, never during presentation.
        controller.appliesPreferredDisplayCriteriaAutomatically = matchesDisplay
      #endif
      updateUIViewController(controller, context: context)
      return controller
    }

    func updateUIViewController(_ controller: AVPlayerViewController, context: Context) {
      if controller.player !== player.output { controller.player = player.output }
      controller.videoGravity = gravity
      controller.showsPlaybackControls = showsControls
      controller.allowsPictureInPicturePlayback = allowsPictureInPicture
    }
  }

  struct SampleView: UIViewRepresentable {
    let layer: CALayer

    fileprivate var framing: XVPVideoTransform?
    var gravity: AVLayerVideoGravity?

    final class Surface: UIView {
      private var attachment = Attachment()
      private weak var previousHost: Surface?
      private weak var nextHost: Surface?
      // UIKit may already have restored the inline hierarchy while it is
      // still moving between windows during the presentation transition.
      private var mounted: Bool { superview != nil }

      override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { attach(attachment.display) }
      }

      override func layoutSubviews() {
        super.layoutSubviews()
        if mounted, let display = attachment.display, display.superlayer == nil {
          attach(display)
        }
        attachment.layout(in: layer)
      }
    }

    func makeUIView(context: Context) -> Surface {
      let view = Surface()
      view.backgroundColor = .black
      view.clipsToBounds = true
      return view
    }

    func updateUIView(_ view: Surface, context: Context) {
      view.frameVideo(framing)
      if let gravity { layer.scale(gravity) }
      view.attach(layer)
    }

    static func dismantleUIView(_ view: Surface, coordinator: ()) { view.attach(nil) }
  }
#endif

extension SampleView.Surface {
  func frameVideo(_ transform: XVPVideoTransform?) {
    guard attachment.framing != transform else { return }
    attachment.framing = transform
    #if os(macOS)
      needsLayout = true
    #else
      setNeedsLayout()
    #endif
  }

  private static var latestPresentation: UInt64 = 0

  func attach(_ next: CALayer?) {
    #if os(macOS)
      guard let layer else { return }
    #endif
    let previous = attachment.display
    let returning = previousHost
    let owned = previous?.superlayer === layer
    if previous !== next {
      // A replacement may borrow the picture before the old presentation
      // disappears. Unlink that middle view without losing the inline host.
      if previousHost?.nextHost === self { previousHost?.nextHost = nextHost }
      if nextHost?.previousHost === self { nextHost?.previousHost = previousHost }
      // A renderer reset can update the full-screen host before the inline
      // one. Keep the order of presentation across layer changes, regardless
      // of which host happens to receive the new layer first.
      if previous == nil {
        Self.latestPresentation &+= 1
        attachment.presentation = Self.latestPresentation
      }
      nextHost = nil
      previousHost = next?.superlayer?.delegate as? SampleView.Surface
      while let newer = previousHost, newer.attachment.presentation > attachment.presentation {
        nextHost = newer
        previousHost = newer.previousHost
      }
      previousHost?.nextHost = self
      nextHost?.previousHost = self
    }
    if attachment.attach(next, to: layer, takeOwnership: nextHost == nil) {
      #if os(macOS)
        needsLayout = true
      #else
        setNeedsLayout()
      #endif
    }
    // The inline view can reappear before a temporary host is dismantled.
    // A paused movie may receive no further SwiftUI or display updates.
    if owned, previous !== next, let returning, returning.mounted,
      let previous, returning.attachment.display === previous, previous.superlayer == nil
    {
      returning.attach(previous)
    }
  }
}

extension SampleView {
  func framed(_ transform: XVPVideoTransform?) -> Self {
    var copy = self
    copy.framing = transform
    return copy
  }

  // Keep ownership independent of the host view's lifecycle. A picture
  // can move to a new host while the previous one still receives updates.
  @MainActor
  struct Attachment {
    var framing: XVPVideoTransform?
    fileprivate var presentation: UInt64 = 0
    private(set) var display: CALayer?

    @discardableResult
    mutating func attach(
      _ next: CALayer?, to host: CALayer, takeOwnership: Bool = true
    ) -> Bool {
      if display === next {
        guard let next, next.superlayer == nil else { return false }
      }
      if display?.superlayer === host { display?.removeFromSuperlayer() }
      display = next
      if let next, takeOwnership || next.superlayer == nil { host.addSublayer(next) }
      return true
    }

    func layout(in host: CALayer) {
      guard let display, display.superlayer === host else { return }
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      #if os(macOS)
        if display.isInSmallWindow {
          display.center()
          return CATransaction.commit()
        }
      #endif
      let size = host.bounds.size
      let (bounds, transform) = framing?.geometry(in: size) ?? (size, CGAffineTransform.identity)
      display.bounds = CGRect(origin: .zero, size: bounds)
      display.position = CGPoint(x: host.bounds.midX, y: host.bounds.midY)
      display.setAffineTransform(transform)
      CATransaction.commit()
    }
  }
}

extension CALayer {
  /// Whether somebody may see this. An application can also draw the layer by itself.
  @MainActor var isSeen: Bool {
    let host = superlayer?.delegate as? SampleView.Surface
    return host.map { $0.window != nil } ?? (superlayer != nil)
  }

  #if os(macOS)
    private static let mark = "xvp.isInSmallWindow"

    /// Whether the small window of a Mac decides how large this layer is, and not the view.
    var isInSmallWindow: Bool { value(forKey: Self.mark) != nil }

    /// Take the size of the small window. In the view stays a note of the system with the
    /// same size, which says where the picture went.
    func enterSmallWindow(_ size: CGSize) {
      setValue(true, forKey: Self.mark)
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      setAffineTransform(.identity)
      bounds = CGRect(origin: .zero, size: size)
      center()
      CATransaction.commit()
    }

    /// Do not follow the view for a while.
    func holdSize() { setValue(true, forKey: Self.mark) }

    /// Stay in the middle of the view.
    func center() {
      guard let host = superlayer else { return }
      position = CGPoint(x: host.bounds.midX, y: host.bounds.midY)
    }

    func leaveSmallWindow() {
      setValue(nil, forKey: Self.mark)
      guard let host = superlayer else { return }
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      bounds = CGRect(origin: .zero, size: host.bounds.size)
      center()
      CATransaction.commit()
    }
  #endif

  /// The two layers that show video have the same property without a common type.
  @MainActor fileprivate func scale(_ gravity: AVLayerVideoGravity) {
    switch self {
    case let layer as AVSampleBufferDisplayLayer:
      if layer.videoGravity != gravity { layer.videoGravity = gravity }
    case let layer as AVPlayerLayer:
      if layer.videoGravity != gravity { layer.videoGravity = gravity }
    default: break
    }
  }
}
