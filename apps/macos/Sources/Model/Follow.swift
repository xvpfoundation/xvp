import Observation

/// Tell somebody about a value now and each time it changes, for as long as its owner exists.
/// For code outside of a view, which has `onChange`.
func follow<Owner: AnyObject, Value: Equatable>(
  _ owner: Owner, _ read: @escaping (Owner) -> Value, _ act: @escaping (Owner, Value) -> Void
) {
  Follower(owner, read, act).look()
}

/// What it reads keeps this alive, so it goes together with the owner.
private final class Follower<Owner: AnyObject, Value: Equatable> {
  private weak var owner: Owner?
  private var last: Value?
  private let read: (Owner) -> Value
  private let act: (Owner, Value) -> Void

  init(
    _ owner: Owner, _ read: @escaping (Owner) -> Value, _ act: @escaping (Owner, Value) -> Void
  ) {
    self.owner = owner
    self.read = read
    self.act = act
  }

  func look() {
    guard let owner else { return }
    let value = withObservationTracking {
      read(owner)
    } onChange: {
      // This comes before the change, so look again after it.
      Task { @MainActor in self.look() }
    }
    guard value != last else { return }
    last = value
    act(owner, value)
  }
}
