#if os(macOS)
  // A closure formed inside SoftwareOutput would inherit MainActor isolation
  // and trap when called by the decoder thread. Pass a free C-compatible function.
  nonisolated func macSeekQueued(_ generation: UInt64) {
    MacSeekSignal.notify(generation)
  }

  // The decoder thread passes only a sequence number. It never needs a
  // reference to a player or to the lifetime of a particular seek.
  @MainActor
  enum MacSeekSignal {
    private static var next: UInt64 = 0
    private static var timers: [UInt64: Task<Void, Error>] = [:]

    static func generation() -> UInt64 {
      next += 1
      return next
    }

    nonisolated static func notify(_ generation: UInt64) {
      Task { @MainActor in
        timers.removeValue(forKey: generation)?.cancel()
      }
    }

    // Only the first sample sends a hint. Preserve the regular timer for
    // EOF, worker failure, full metadata queues and missed notifications.
    static func wait(_ generation: UInt64, for delay: Duration) async throws -> Bool {
      try Task.checkCancellation()
      let timer = Task { try await Task.sleep(for: delay) }
      timers[generation] = timer
      defer { timers[generation] = nil }
      _ = await withTaskCancellationHandler {
        await timer.result
      } onCancel: {
        timer.cancel()
      }
      try Task.checkCancellation()
      return timer.isCancelled
    }
  }
#endif
