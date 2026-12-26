@testable import XVP

extension Player {
  /// A player that nothing outside of the test can stop.
  ///
  /// It pauses like any other when the headphones of this Mac are gone or the Mac goes to
  /// sleep. Whoever works here while the tests run takes off theirs now and then, and then a
  /// film stands still in whatever test plays at that moment.
  static func undisturbed() -> Player {
    let player = Player()
    player.handlesInterruptions = false
    return player
  }
}
