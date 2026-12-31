import AppKit
import SwiftUI

/// Skips with a click. While somebody holds it the film goes fast, and on a trackpad that feels
/// pressure it goes faster the harder they press.
struct ForwardButton: View {
  let session: Session
  @State private var isPressed = false

  var body: some View {
    let skip = session.preferences.skip
    let title = String(localized: .macForwardSeconds(skip))
    ControlFace(size: .large, isPressed: isPressed) {
      ZStack {
        Label(title, systemImage: "goforward.\(skip)").accessibilityHidden(true)
        PressureButton(
          title: title,
          help: session.preferences.keys.help(
            String(localized: .macGoForwardSeconds(skip)), .forward)
        ) {
          session.skip(forward: true, quietly: true)
        } hold: {
          session.goFast($0)
        } press: {
          isPressed = $0
        }
      }
    }
  }
}

/// Tells a click from a press that stays.
final class Press {
  /// The levels of pressure. A mouse has only the first.
  static let levels = 3

  var click: () -> Void = {}
  /// How hard it is, from 1 to ``levels``. Nil once it is over.
  var hold: (Int?) -> Void = { _ in }
  private var level = 0
  private var isHeld = false
  private var waiting: Task<Void, Never>?

  func change(to new: Int, isInside: Bool = true) {
    let old = level
    level = new
    if new == 0 {
      waiting?.cancel()
      if isHeld {
        hold(nil)
      } else if old == 0 || isInside {
        // The keyboard and VoiceOver send only this. Whoever slides off the button wants nothing.
        click()
      }
      isHeld = false
    } else if isHeld {
      hold(new)
    } else if old == 0 {
      waiting = Task {
        try? await Task.sleep(for: .milliseconds(350))
        guard !Task.isCancelled else { return }
        isHeld = true
        hold(level)
      }
    }
  }
}

/// What draws nothing has no focus ring either, so whoever uses the keyboard could not see it.
private final class ClearButton: NSButton {
  /// Without this, a button that feels pressure never says that somebody let go outside of it.
  override func mouseDown(with event: NSEvent) { super.mouseDown(with: event) }

  private var circle: NSBezierPath { NSBezierPath(ovalIn: bounds) }

  override func hitTest(_ point: NSPoint) -> NSView? {
    guard circle.contains(convert(point, from: superview)) else { return nil }
    return super.hitTest(point)
  }

  override var focusRingMaskBounds: NSRect { bounds }
  override func drawFocusRingMask() { circle.fill() }
}

/// The button of the system that feels pressure. It draws nothing, and the system gives the
/// taps for each level.
private struct PressureButton: NSViewRepresentable {
  let title: String
  let help: String
  let click: () -> Void
  let hold: (Int?) -> Void
  let press: (Bool) -> Void

  final class Coordinator: NSObject {
    let press = Press()
    var changed: (Bool) -> Void = { _ in }

    @objc func pressed(_ button: NSButton) {
      changed(button.integerValue > 0)
      let pointer = NSApp.currentEvent.map { button.convert($0.locationInWindow, from: nil) }
      press.change(
        to: button.integerValue,
        isInside: pointer.map { NSBezierPath(ovalIn: button.bounds).contains($0) } ?? true)
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeNSView(context: Context) -> NSButton {
    let button = ClearButton(
      title: "", target: context.coordinator, action: #selector(Coordinator.pressed))
    button.setButtonType(.multiLevelAccelerator)
    button.maxAcceleratorLevel = Press.levels
    button.isContinuous = false
    button.isTransparent = true
    return button
  }

  func updateNSView(_ button: NSButton, context: Context) {
    let coordinator = context.coordinator
    coordinator.press.click = click
    coordinator.press.hold = hold
    coordinator.changed = press
    button.isEnabled = context.environment.isEnabled
    button.toolTip = help
    button.setAccessibilityLabel(title)
  }

  func sizeThatFits(
    _ proposal: ProposedViewSize, nsView: NSButton, context: Context
  ) -> CGSize? { proposal.replacingUnspecifiedDimensions() }
}
