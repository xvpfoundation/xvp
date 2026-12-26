import AppKit
import VisionKit

/// Lets a viewer select, copy and look up the words in a picture that stands still.
final class LiveText: NSView, ImageAnalysisOverlayViewDelegate {
  static let analyzer = ImageAnalyzer()

  /// Hears which words are selected.
  var onSelect: (String) -> Void = { _ in }

  /// It takes a lot of memory, even without words, so it comes with the first ones.
  private var overlay: ImageAnalysisOverlayView?
  /// Where the picture is, as a share of this view.
  private var place = CGRect(x: 0, y: 0, width: 1, height: 1)

  private func makeOverlay() -> ImageAnalysisOverlayView {
    let overlay = ImageAnalysisOverlayView(frame: bounds)
    overlay.autoresizingMask = [.width, .height]
    overlay.delegate = self
    overlay.preferredInteractionTypes = .automaticTextOnly
    addSubview(overlay)
    self.overlay = overlay
    return overlay
  }

  func show(_ words: ImageAnalysis?, at place: CGRect, above bottom: CGFloat, hasButton: Bool) {
    let hasMoved = self.place != place
    self.place = place
    guard let overlay = overlay ?? words.map({ _ in makeOverlay() }) else { return }
    if hasMoved { overlay.setContentsRectNeedsUpdate() }
    // The button that marks all words stays above the controls.
    let insets = NSEdgeInsets(top: 0, left: 0, bottom: bottom, right: Layout.margin)
    if overlay.supplementaryInterfaceContentInsets.bottom != bottom {
      overlay.supplementaryInterfaceContentInsets = insets
    }
    overlay.setSupplementaryInterfaceHidden(!hasButton, animated: true)
    guard overlay.analysis !== words else { return }
    if words == nil { overlay.resetSelection() }
    overlay.analysis = words
  }

  /// Everything next to the words belongs to the film: a click shows the controls, and a drag
  /// moves the window.
  override func hitTest(_ point: NSPoint) -> NSView? {
    guard let overlay, overlay.analysis != nil, let hit = super.hitTest(point) else { return nil }
    var place = overlay.convert(point, from: superview)
    // The overlay counts from the top, although it says that it is not flipped.
    place.y = overlay.bounds.height - place.y
    let isForWords =
      overlay.hasActiveTextSelection || overlay.hasInteractiveItem(at: place)
      || overlay.hasSupplementaryInterface(at: place)
    return isForWords ? hit : nil
  }

  func contentsRect(for overlayView: ImageAnalysisOverlayView) -> CGRect { place }

  func textSelectionDidChange(_ overlayView: ImageAnalysisOverlayView) {
    onSelect(overlayView.selectedText)
  }
}
