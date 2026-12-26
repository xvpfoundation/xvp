#if !os(tvOS)
  import Foundation
  import XVPBridge

  /// Something to do for a download.
  enum DownloadStep: Sendable {
    case load(Errand)
    case write(String, Data)
    case delete(String)
    case failed(CoreFailure)
    case done
  }

  /// Something to load, either into the file with this name or into memory.
  struct Errand: Sendable {
    let name: String
    let fetch: Fetch
    let isFile: Bool
  }

  /// How far a download is.
  struct DownloadProgress: Codable, Equatable, Sendable {
    var bytes: UInt64 = 0
    /// Of everything. A guess that gets better, unless it is exact.
    var total: UInt64?
    var isExact = false
    var fraction = 0.0
  }

  /// What Rust knows of one download.
  ///
  /// It cannot be copied, so nobody can hold on to a download that is gone. Whoever owns it
  /// makes one call at a time.
  struct DownloadPlan: ~Copyable {
    /// The most bytes that go into memory.
    static let readLimit = Int64(XVP_DOWNLOAD_READ)

    private let pointer: OpaquePointer

    init?(_ address: URL, _ options: Downloads.Options) {
      let audio = options.audioLanguages.joined(separator: "\n")
      let subtitles = options.subtitleLanguages.joined(separator: "\n")
      let made = withBridged(address.absoluteString) { address in
        withBridged(audio) { audio in
          withBridged(subtitles) { subtitles in
            var choice = XVPDownloadChoice(
              max_height: options.maximumHeight.map { UInt32(clamping: $0) } ?? 0,
              high_dynamic_range: options.prefersHighDynamicRange ? 1 : 0,
              audio: audio, subtitles: subtitles)
            return xvp_apple_v1_download_new(address, &choice)
          }
        }
      }
      guard let made else { return nil }
      pointer = made
    }

    /// Go on from a written state, unless that is damaged.
    init?(state: Data) {
      let read = state.withUnsafeBytes { bytes in
        xvp_apple_v1_download_read(
          bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count))
      }
      guard let read else { return nil }
      pointer = read
    }

    deinit { xvp_apple_v1_download_close(pointer) }

    // MARK: Before the first step

    func found(_ name: String, bytes: UInt64) {
      withBridged(name) { xvp_apple_v1_download_found(pointer, $0, bytes) }
    }

    /// The system still loads this for a process that has ended.
    func expect(_ name: String) {
      withBridged(name) { xvp_apple_v1_download_expect(pointer, $0) }
    }

    func renew(_ address: URL) {
      withBridged(address.absoluteString) { xvp_apple_v1_download_renew(pointer, $0) }
    }

    // MARK: Step by step

    /// The next thing to do, or nil if there is nothing at this time.
    func next(at time: UInt64) -> DownloadStep? {
      let step = xvp_apple_v1_download_next(pointer, time)
      switch step.kind {
      case .none: return nil
      case .read, .store:
        return .load(
          Errand(name: String(step.name), fetch: Fetch(step), isFile: step.kind == .store))
      case .write: return .write(String(step.name), Data(step.data))
      case .delete: return .delete(String(step.name))
      case .failed:
        let failure = try? JSONDecoder().decode(CoreFailure.self, from: Data(step.data))
        return .failed(failure ?? CoreFailure(code: "media", message: "", status: nil))
      case .done: return .done
      }
    }

    /// When to ask again, on the clock of ``PlayerCore/now()``.
    var due: UInt64 { xvp_apple_v1_download_due(pointer) }

    /// Whether an answer is what was asked for, and then the length of the whole resource.
    static func judge(
      _ answer: Answer, range: ClosedRange<UInt64>?, bytes: UInt64, isFile: Bool
    ) -> (isGood: Bool, total: Int64) {
      let verdict = withBridged(answer) {
        xvp_apple_v1_download_judge(
          $0, range.map { Int64(clamping: $0.lowerBound) } ?? -1,
          range.map { Int64(clamping: $0.upperBound) } ?? -1, bytes, isFile ? 1 : 0)
      }
      return (verdict.good != 0, verdict.total)
    }

    func received(_ name: String, _ body: Data, address: String, total: Int64) {
      withBridged(name) { name in
        withBridged(address) { address in
          body.withUnsafeBytes { bytes in
            xvp_apple_v1_download_received(
              pointer, name, bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count),
              address, total)
          }
        }
      }
    }

    func stored(_ name: String, bytes: UInt64, total: Int64) {
      withBridged(name) { xvp_apple_v1_download_stored(pointer, $0, bytes, total) }
    }

    func refused(_ name: String, _ answer: Answer) {
      withBridged(name) { name in
        withBridged(answer) {
          xvp_apple_v1_download_refused(pointer, PlayerCore.now(), name, $0)
        }
      }
    }

    func broke(_ name: String, _ cause: XVPCause) {
      withBridged(name) {
        xvp_apple_v1_download_broke(pointer, PlayerCore.now(), $0, cause)
      }
    }

    // MARK: How it stands

    /// Count the bytes that have arrived of files that are not complete.
    func progress(arriving: UInt64) -> DownloadProgress {
      let progress = xvp_apple_v1_download_progress(pointer, arriving)
      return DownloadProgress(
        bytes: progress.bytes, total: UInt64(exactly: progress.total),
        isExact: progress.exact != 0, fraction: progress.fraction)
    }

    /// Whether the rest has room on a disk with so many free bytes. What is arriving takes room
    /// already.
    func fits(arriving: UInt64, free: UInt64) -> Bool {
      xvp_apple_v1_download_fits(pointer, arriving, free) != 0
    }
  }

  extension Fetch {
    fileprivate init(_ step: XVPDownloadStep) {
      let first = UInt64(exactly: step.first)
      let last = UInt64(exactly: step.last)
      let range: ClosedRange<UInt64>? =
        if let first, let last, first <= last { first...last } else { nil }
      self.init(
        id: 0, address: String(step.address), range: range,
        reason: Reason(rawValue: step.reason.rawValue) ?? .media,
        isHeaderOnly: false, isFresh: false, isAnonymous: false, patience: nil)
    }
  }
#endif
