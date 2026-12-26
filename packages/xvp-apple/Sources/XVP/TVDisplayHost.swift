#if os(tvOS)
  import AVKit
  import SwiftUI

  @MainActor protocol TVDisplayManaging: AnyObject {
    var preferredDisplayCriteria: AVDisplayCriteria? { get set }
  }

  extension AVDisplayManager: TVDisplayManaging {}

  /// Follow the actual presentation window, including changes in key status
  /// that don't trigger a SwiftUI update. tvOS applies the viewer's Match Content settings.
  struct TVDisplayHost: UIViewRepresentable {
    let criteria: AVDisplayCriteria?

    func makeUIView(context: Context) -> Surface { Surface() }
    func updateUIView(_ view: Surface, context: Context) { view.criteria = criteria }
    static func dismantleUIView(_ view: Surface, coordinator: ()) { view.criteria = nil }

    final class Surface: UIView {
      private let lease = Lease()
      var criteria: AVDisplayCriteria? {
        didSet { if criteria !== oldValue { updateHint() } }
      }

      override func didMoveToWindow() {
        super.didMoveToWindow()
        let center = NotificationCenter.default
        for name in [UIWindow.didBecomeKeyNotification, UIWindow.didResignKeyNotification] {
          center.removeObserver(self, name: name, object: nil)
          if let window {
            center.addObserver(
              self, selector: #selector(keyChanged(_:)), name: name, object: window)
          }
        }
        updateHint()
      }

      @objc private func keyChanged(_ note: Notification) {
        guard let window, note.object as? UIWindow === window else { return }
        if note.name == UIWindow.didResignKeyNotification { lease.release() } else { updateHint() }
      }

      private func updateHint() {
        lease.update(criteria, key: window?.isKeyWindow == true, display: window?.avDisplayManager)
      }
    }

    @MainActor final class Lease {
      // Old and new presentation trees may coexist. Neither the window's
      // display manager nor the SwiftUI host should be kept alive here.
      private static let owners = NSMapTable<AnyObject, Lease>(
        keyOptions: [.weakMemory, .objectPointerPersonality], valueOptions: .weakMemory)
      private static var nextOrder: UInt64 = 0
      private let order: UInt64
      private weak var display: (any TVDisplayManaging)?
      private var requested: AVDisplayCriteria?
      private var installed: AVDisplayCriteria?

      init() {
        Self.nextOrder &+= 1
        order = Self.nextOrder
      }

      func update(
        _ criteria: AVDisplayCriteria?, key: Bool,
        display manager: @autoclosure () -> (any TVDisplayManaging)?
      ) {
        guard key, let criteria, let manager = manager() else { return release() }
        if display !== manager {
          release()
          display = manager
          let previous = Self.owners.object(forKey: manager)
          // Key-window notifications can arrive in either observer order.
          if let previous, previous.order > order { return }
          Self.owners.setObject(self, forKey: manager)
          if previous?.requested === criteria, let existing = previous?.installed,
            existing === manager.preferredDisplayCriteria
          {
            requested = criteria
            installed = existing
            return
          }
        } else {
          guard Self.owners.object(forKey: manager) === self, requested !== criteria,
            let installed, installed === manager.preferredDisplayCriteria
          else { return }
        }
        manager.preferredDisplayCriteria = criteria
        requested = criteria
        // The property is @NSCopying. Keep the actual stored object so we
        // can distinguish a subsequent AVKit write from our own.
        installed = manager.preferredDisplayCriteria
      }

      func release() {
        defer {
          display = nil
          requested = nil
          installed = nil
        }
        guard let display, Self.owners.object(forKey: display) === self else { return }
        Self.owners.removeObject(forKey: display)
        if let installed, installed === display.preferredDisplayCriteria {
          display.preferredDisplayCriteria = nil
        }
      }
    }
  }
#endif
