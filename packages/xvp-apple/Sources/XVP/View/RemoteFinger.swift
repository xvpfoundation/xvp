#if os(tvOS)
  import SwiftUI

  extension View {
    /// Tells presses on the left and the right of the remote, and a finger that moves over it.
    ///
    /// SwiftUI has one command for both, so a finger that wanders a little would jump as far as
    /// a press.
    func onRemote(
      isActive: Bool, press: @escaping (MoveCommandDirection) -> Void,
      swipe: @escaping (_ points: CGFloat, _ speed: CGFloat) -> Void
    ) -> some View {
      modifier(RemoteInput(isActive: isActive, press: press, swipe: swipe))
    }
  }

  private struct RemoteInput: ViewModifier {
    let isActive: Bool
    let press: (MoveCommandDirection) -> Void
    let swipe: (CGFloat, CGFloat) -> Void
    @State private var finger = RemoteFinger()

    func body(content: Content) -> some View {
      content
        .background { RemoteSurface(finger: finger) }
        .onMoveCommand(perform: isActive ? { if !finger.isSwiping { press($0) } } : nil)
        .onChange(of: isActive, initial: true) { finger.onSwipe = isActive ? swipe : nil }
    }
  }

  /// A finger on the remote. Its touches go to whatever has the focus, so the window hears them.
  @MainActor final class RemoteFinger: NSObject, UIGestureRecognizerDelegate {
    var onSwipe: ((_ points: CGFloat, _ speed: CGFloat) -> Void)?
    private let pan = UIPanGestureRecognizer()
    private let arrow = UILongPressGestureRecognizer()
    private var moved: ContinuousClock.Instant?

    override init() {
      super.init()
      pan.allowedTouchTypes = [UITouch.TouchType.indirect.rawValue as NSNumber]
      pan.addTarget(self, action: #selector(move))
      arrow.allowedPressTypes = [UIPress.PressType.leftArrow, .rightArrow].map {
        $0.rawValue as NSNumber
      }
      arrow.minimumPressDuration = 0
      for recognizer in [pan, arrow] {
        recognizer.cancelsTouchesInView = false
        recognizer.delegate = self
      }
    }

    /// Whether a command to move comes from the finger. The system can send it a little later.
    var isSwiping: Bool {
      guard arrow.state != .began, arrow.state != .changed, let moved else { return false }
      return moved.duration(to: .now) < .milliseconds(300)
    }

    func attach(to window: UIWindow?) {
      for recognizer in [pan, arrow] where recognizer.view !== window {
        recognizer.view?.removeGestureRecognizer(recognizer)
        window?.addGestureRecognizer(recognizer)
      }
    }

    @objc private func move() {
      guard pan.state == .began || pan.state == .changed else { return }
      moved = .now
      onSwipe?(pan.translation(in: nil).x, abs(pan.velocity(in: nil).x))
      pan.setTranslation(.zero, in: nil)
    }

    /// A finger that goes down looks for the menus.
    func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
      guard recognizer === pan else { return true }
      let speed = pan.velocity(in: nil)
      return abs(speed.x) > abs(speed.y)
    }

    /// The system moves the focus with recognizers of its own.
    func gestureRecognizer(
      _ recognizer: UIGestureRecognizer,
      shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer
    ) -> Bool { true }
  }

  private struct RemoteSurface: UIViewRepresentable {
    let finger: RemoteFinger

    func makeUIView(context: Context) -> Surface { Surface(finger: finger) }
    func updateUIView(_ view: Surface, context: Context) {}
    static func dismantleUIView(_ view: Surface, coordinator: ()) { view.finger.attach(to: nil) }

    final class Surface: UIView {
      let finger: RemoteFinger

      init(finger: RemoteFinger) {
        self.finger = finger
        super.init(frame: .zero)
        isUserInteractionEnabled = false
      }

      @available(*, unavailable)
      required init?(coder: NSCoder) { nil }

      override func didMoveToWindow() { finger.attach(to: window) }
    }
  }
#endif
