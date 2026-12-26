#if os(macOS)
  import Testing

  @testable import XVP

  @MainActor
  struct MacSeekSignalTests {
    @Test func hintCannotResumeAnotherGeneration() async throws {
      let old = MacSeekSignal.generation()
      let current = MacSeekSignal.generation()
      // The next actor turn delivers a stale hint while the new seek waits.
      MacSeekSignal.notify(old)
      #expect(try await !MacSeekSignal.wait(current, for: .milliseconds(5)))
      MacSeekSignal.notify(current)
      #expect(try await MacSeekSignal.wait(current, for: .seconds(2)))
      #expect(try await !MacSeekSignal.wait(current, for: .milliseconds(5)))
    }

    @Test func cancelledHintCannotSatisfyASeek() async {
      let token = MacSeekSignal.generation()
      let (start, signal) = AsyncStream<Void>.makeStream()
      let waiting = Task { @MainActor in
        signal.finish()
        return try await MacSeekSignal.wait(token, for: .seconds(2))
      }
      for await _ in start {}
      waiting.cancel()
      MacSeekSignal.notify(token)
      await #expect(throws: CancellationError.self) { try await waiting.value }
    }
  }
#endif
