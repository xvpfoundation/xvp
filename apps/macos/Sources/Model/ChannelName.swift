/// What people call a number of loudspeakers.
nonisolated enum ChannelName {
  static func of(_ count: Int?) -> String? {
    switch count {
    case nil: nil
    case 1: "Mono"
    case 2: "Stereo"
    case 6: "5.1"
    case 8: "7.1"
    case let count?: "\(count) channels"
    }
  }
}
