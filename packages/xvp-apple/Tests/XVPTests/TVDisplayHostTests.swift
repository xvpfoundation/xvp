#if os(tvOS)
  import AVFoundation
  import Testing

  @testable import XVP

  @MainActor
  struct TVDisplayHostTests {
    @MainActor private final class Display: TVDisplayManaging {
      var writes = 0
      var storedCopy: AVDisplayCriteria?
      private var stored: AVDisplayCriteria?
      var preferredDisplayCriteria: AVDisplayCriteria? {
        get { stored }
        set {
          writes += 1
          stored = newValue == nil ? nil : storedCopy ?? newValue
        }
      }
    }

    private func hint(_ rate: Float) throws -> AVDisplayCriteria {
      var format: CMVideoFormatDescription?
      let status = CMVideoFormatDescriptionCreate(
        allocator: nil, codecType: kCMVideoCodecType_H264, width: 1920, height: 1080,
        extensions: nil, formatDescriptionOut: &format)
      try #require(status == 0)
      return AVDisplayCriteria(refreshRate: rate, formatDescription: try #require(format))
    }

    @Test func keyWindowOnlyAndReleaseOnMove() throws {
      let lease = TVDisplayHost.Lease()
      let first = Display()
      let second = Display()
      let film = try hint(24)
      let sport = try hint(60)
      var lookups = 0
      func lookup() -> Display {
        lookups += 1
        return first
      }

      lease.update(film, key: false, display: lookup())
      lease.update(nil, key: true, display: lookup())
      #expect(lookups == 0)
      lease.update(film, key: true, display: lookup())
      lease.update(film, key: true, display: first)
      #expect(first.writes == 1)
      #expect(first.preferredDisplayCriteria === film)
      lease.update(sport, key: true, display: first)
      #expect(first.writes == 2)
      #expect(first.preferredDisplayCriteria === sport)

      lease.update(sport, key: false, display: lookup())
      #expect(lookups == 1)
      #expect(first.preferredDisplayCriteria == nil)
      lease.update(sport, key: true, display: first)
      lease.update(sport, key: true, display: second)
      #expect(first.preferredDisplayCriteria == nil)
      #expect(first.writes == 5)
      #expect(second.preferredDisplayCriteria === sport)
      lease.update(sport, key: true, display: nil)
      lease.release()
      #expect(second.writes == 2)
      #expect(second.preferredDisplayCriteria == nil)
    }

    @Test(arguments: [false, true])
    func overlappingHostsDoNotClearTheNewerHint(_ newerFirst: Bool) throws {
      let old = TVDisplayHost.Lease()
      let new = TVDisplayHost.Lease()
      let display = Display()
      let film = try hint(24)
      let sport = try hint(60)
      if !newerFirst { old.update(film, key: true, display: display) }
      new.update(film, key: true, display: display)
      old.update(sport, key: true, display: display)
      old.release()
      #expect(display.writes == 1)
      #expect(display.preferredDisplayCriteria === film)
      new.update(nil, key: true, display: display)
      #expect(display.writes == 2)
      #expect(display.preferredDisplayCriteria == nil)
    }

    @Test func managerCopiesAndExternalOverrides() throws {
      let lease = TVDisplayHost.Lease()
      let display = Display()
      let film = try hint(24)
      let copy = try hint(24)
      display.storedCopy = copy
      lease.update(film, key: true, display: display)
      #expect(display.preferredDisplayCriteria === copy)
      lease.release()
      #expect(display.preferredDisplayCriteria == nil)

      display.storedCopy = nil
      lease.update(film, key: true, display: display)
      let external = try hint(24)
      display.preferredDisplayCriteria = external
      lease.update(try hint(30), key: true, display: display)
      lease.release()
      #expect(display.preferredDisplayCriteria === external)
      #expect(display.writes == 4)
    }
  }
#endif
