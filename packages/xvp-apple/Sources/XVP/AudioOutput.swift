#if os(iOS)
  import AVFAudio

  /// A choice on the app's shared audio session. Rebuild the list after
  /// a route change. Keep device identifiers local to this process.
  @MainActor public struct XVPAudioOutput {
    /// What a choice does to the output.
    public enum Kind: Sendable, Equatable {
      /// Remove the temporary speaker override.
      case automatic
      /// Also switches the input to the built-in microphone.
      case speaker
      /// A named output on the currently connected USB accessory.
      case accessory(String)
    }

    /// Why ``select()`` changed nothing.
    public enum Failure: Error {
      /// The category, the route or the accessory is not the one that the list was made for.
      case unavailable
    }

    /// What ``select()`` does.
    public let kind: Kind
    private let category: AVAudioSession.Category
    private let ports: [String]
    private let source: NSNumber?

    private init(
      _ kind: Kind, category: AVAudioSession.Category, ports: [String], source: NSNumber? = nil
    ) {
      self.kind = kind
      self.category = category
      self.ports = ports
      self.source = source
    }

    /// What the user can choose now. Empty if the session has no output. ``Kind/automatic`` and
    /// ``Kind/speaker`` are there only in the category `playAndRecord`.
    public static var choices: [Self] {
      let session = AVAudioSession.sharedInstance()
      return choices(
        category: session.category, ports: session.currentRoute.outputs.map(\.uid),
        sources: (session.outputDataSources ?? []).map { ($0.dataSourceID, $0.dataSourceName) })
    }

    static func choices(
      category: AVAudioSession.Category, ports: [String], sources: [(NSNumber, String)]
    ) -> [Self] {
      guard !ports.isEmpty else { return [] }
      var result: [Self] = []
      if category == .playAndRecord {
        result.append(Self(.automatic, category: category, ports: ports))
        result.append(Self(.speaker, category: category, ports: ports))
      }
      let groups = Dictionary(grouping: sources, by: { $0.0 })
      for (id, name) in sources {
        guard groups[id]?.count == 1 else { continue }
        result.append(Self(.accessory(name), category: category, ports: ports, source: id))
      }
      return result
    }

    /// Requests a session-wide change. Inspect currentRoute following the
    /// route change notification to determine actual output. The host owns
    /// session activation, category, user consent and input policy.
    public func select() throws {
      let session = AVAudioSession.sharedInstance()
      guard session.category == category, session.currentRoute.outputs.map(\.uid) == ports
      else { throw Failure.unavailable }
      switch kind {
      case .automatic, .speaker:
        try session.overrideOutputAudioPort(kind == .speaker ? .speaker : .none)
      case .accessory(let name):
        let matches = session.outputDataSources?.filter { $0.dataSourceID == source } ?? []
        guard matches.count == 1, matches[0].dataSourceName == name
        else { throw Failure.unavailable }
        try session.setOutputDataSource(matches[0])
      }
    }
  }
#endif
