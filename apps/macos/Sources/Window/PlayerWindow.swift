import AppKit

/// A window that is nothing but its film. The title bar lies over the picture, and goes with
/// the controls.
final class PlayerWindow: NSWindow {
  /// Keys that no menu and no control wanted. Returns whether it knows the key.
  var onKey: (NSEvent) -> Bool = { _ in false }
  var onCopy: () -> Void = {}
  /// Somebody uses the controls with the keyboard.
  var onFocusChanged: (Bool) -> Void = { _ in }

  override func makeFirstResponder(_ responder: NSResponder?) -> Bool {
    let accepted = super.makeFirstResponder(responder)
    if accepted { onFocusChanged(firstResponder != nil && firstResponder !== self) }
    return accepted
  }

  var onControlKey: () -> Void = {}
  var onEnlarge: () -> Void = {}
  /// Where two fingers began to scroll. Controls that appear below the pointer meanwhile would
  /// get the rest, and nobody would hear of the end.
  weak var scrolled: NSView?

  init(size: CGSize) {
    super.init(
      contentRect: CGRect(origin: .zero, size: size),
      styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
      backing: .buffered, defer: true)
    titlebarAppearsTransparent = true
    // A film looks the same by day and by night.
    appearance = NSAppearance(named: .darkAqua)
    backgroundColor = .black
    isReleasedWhenClosed = false
    // Otherwise all films of the last time would play at once after a restart.
    isRestorable = false
    tabbingMode = .disallowed
    collectionBehavior = [.fullScreenPrimary, .managed]
    acceptsMouseMovedEvents = true
  }

  /// A list in the side panel would take the arrows and the letters, which it has no use for.
  override func sendEvent(_ event: NSEvent) {
    if event.type == .keyDown,
      firstResponder !== self || event.specialKey == .tab || event.specialKey == .backTab
    {
      onControlKey()
    }
    if event.type == .keyDown, firstResponder is NSTableView, !Self.isForList(event),
      onKey(event)
    {
      return
    }
    if event.type == .scrollWheel {
      if event.phase == .began || event.phase == .mayBegin { scrolled = nil }
      if !event.phase.isEmpty, let scrolled { return scrolled.scrollWheel(with: event) }
    }
    super.sendEvent(event)
  }

  private static func isForList(_ event: NSEvent) -> Bool {
    let keys: [NSEvent.SpecialKey] = [
      .upArrow, .downArrow, .pageUp, .pageDown, .home, .end, .delete, .deleteForward,
      .carriageReturn, .enter, .tab, .backTab,
    ]
    // Escape is no special key. It comes back through `cancelOperation`.
    return event.specialKey.map(keys.contains) ?? (event.keyCode == 53)
  }

  /// The menu has “+”, which needs the shift key on many keyboards. People press “=”.
  override func performKeyEquivalent(with event: NSEvent) -> Bool {
    if super.performKeyEquivalent(with: event) { return true }
    let modifiers = event.modifierFlags.intersection([.command, .option, .control, .shift])
    guard modifiers == .command, event.charactersIgnoringModifiers == "=" else { return false }
    onEnlarge()
    return true
  }

  override func keyDown(with event: NSEvent) {
    if !onKey(event) { super.keyDown(with: event) }
  }

  /// The system calls this for Escape, before the key arrives.
  override func cancelOperation(_ sender: Any?) {
    if let event = NSApp.currentEvent, event.type == .keyDown { _ = onKey(event) }
  }

  /// Copy in the Edit menu copies the selected words, or the picture.
  @objc func copy(_ sender: Any?) { onCopy() }

  /// The bar with the title and the three buttons.
  private var titleBar: NSView? { standardWindowButton(.closeButton)?.superview?.superview }

  /// The height of the bar with the title.
  var titleBarHeight: CGFloat { frame.height - contentLayoutRect.height }

  func showTitleBar(_ isVisible: Bool, animated: Bool = true) {
    guard let titleBar else { return }
    NSAnimationContext.runAnimationGroup { context in
      context.duration = animated ? Chrome.fade : 0
      titleBar.animator().alphaValue = isVisible ? 1 : 0
    }
  }
}
