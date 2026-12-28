import Observation

/// Whether the controls and the title bar are there. They come with the pointer, and leave
/// by themselves.
@Observable final class Chrome {
  /// What keeps the controls on the screen.
  enum Reason: Hashable {
    case pointer, titleBar, panel, scrubbing, menu, music, failure, voiceOver, keyboard
  }

  /// How long it takes to come and to go, in seconds.
  static let fade = 0.25

  private(set) var isVisible = true
  /// Tells the window, which owns the title bar and the pointer.
  @ObservationIgnored var changed: (Bool) -> Void = { _ in }
  @ObservationIgnored private var reasons: Set<Reason> = []
  @ObservationIgnored private var leaving: Task<Void, Never>?
  @ObservationIgnored private let time: Duration

  init(time: Duration = .seconds(2.5)) { self.time = time }

  /// Whether time alone hides the controls. It does not while a film stands still, but a click
  /// or a pointer that leaves does, so that a viewer can look at the whole frame.
  var leavesByItself = true {
    didSet { if isVisible, leavesByItself != oldValue { show() } }
  }

  /// Somebody moved the pointer or pressed a key. Whoever goes through the controls with the
  /// keyboard needs more time.
  func show(longer: Bool = false) {
    set(true)
    leaving?.cancel()
    guard reasons.isEmpty, leavesByItself else { return }
    leaving = Task {
      try? await Task.sleep(for: longer ? time * 4 : time)
      if !Task.isCancelled { hide() }
    }
  }

  /// Nothing happens while there is a reason to stay.
  func hide() {
    guard reasons.isEmpty else { return }
    leaving?.cancel()
    set(false)
  }

  func toggle() { isVisible ? hide() : show() }

  func hold(_ reason: Reason, _ isHeld: Bool) {
    let changed = isHeld ? reasons.insert(reason).inserted : reasons.remove(reason) != nil
    if changed { show() }
  }

  private func set(_ visible: Bool) {
    guard isVisible != visible else { return }
    isVisible = visible
    changed(visible)
  }
}
