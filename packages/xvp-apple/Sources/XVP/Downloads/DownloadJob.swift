#if !os(tvOS)
  import Foundation
  import XVPBridge

  /// One download, with what the system does for it. Only the worker touches it.
  final class DownloadJob {
    /// A request on its way.
    struct Transfer {
      let ticket: Ticket
      /// The system waits for this time, if there is one.
      var start: Date?
      /// Nil while the application prepares the request.
      var task: URLSessionTask?
      var preparation: Task<Void, Never>?
      var arrived: Int64 = 0

      func cancel() {
        preparation?.cancel()
        task?.cancel()
      }
    }

    let folder: DownloadFolder
    var record: DownloadRecord
    /// The last thing that the application wanted.
    var order = 0
    /// By the names that Rust gave them.
    var transfers: [String: Transfer] = [:]
    /// What the application heard last.
    var told: DownloadProgress?
    private var plan: DownloadPlan?
    private var isMeasured = false

    init(_ record: DownloadRecord, in base: URL) {
      self.record = record
      folder = DownloadFolder(record, in: base)
    }

    var isRunning: Bool { record.phase == .running }
    var hasBegun: Bool { plan != nil }
    var due: UInt64 { plan?.due ?? .max }

    /// Bytes that are here of files that are not complete.
    private var arriving: UInt64 {
      transfers.values.reduce(0) { $0 + UInt64(clamping: $1.arrived) }
    }

    /// How far it is now. Nil while the plan does not know its files, because each plan and
    /// each new address begins at zero. The record keeps the last answer until then.
    @discardableResult func measure() -> DownloadProgress? {
      guard var progress = plan?.progress(arriving: arriving), progress.total != nil else {
        return nil
      }
      progress.fraction = max(progress.fraction, record.progress.fraction)
      record.progress = progress
      return progress
    }

    /// Look at what is there, and go on from that.
    func begin() {
      let state = try? Data(contentsOf: folder.media.appending(path: XVP_DOWNLOAD_STATE))
      if let plan = state.flatMap(DownloadPlan.init(state:)) {
        if record.isRenewed { plan.renew(record.address) }
        begin(plan)
      } else if let plan = DownloadPlan(record.url, record.options) {
        if record.address != record.url { plan.renew(record.address) }
        begin(plan)
      }
    }

    private func begin(_ plan: consuming DownloadPlan) {
      for file in folder.contents() where file.name != XVP_DOWNLOAD_STATE {
        plan.found(file.name, bytes: file.bytes)
      }
      for name in transfers.keys { plan.expect(name) }
      self.plan = consume plan
      isMeasured = false
    }

    func renew() { plan?.renew(record.address) }

    func next(at time: UInt64) -> DownloadStep? { plan?.next(at: time) ?? nil }

    /// Whether the disk has room, as far as one can say before it is full. A guess about a
    /// stream refuses nothing.
    func fits() -> Bool {
      guard !isMeasured else { return true }
      isMeasured = true
      guard measure()?.isExact == true, let free = folder.free() else { return true }
      return plan?.fits(arriving: arriving, free: free) ?? true
    }

    func refused(_ name: String, _ answer: Answer) { plan?.refused(name, answer) }
    func broke(_ name: String, _ cause: XVPCause) { plan?.broke(name, cause) }

    func stored(_ name: String, bytes: UInt64, total: Int64) {
      plan?.stored(name, bytes: bytes, total: total)
    }

    func received(_ name: String, _ body: Data, address: String, total: Int64) {
      plan?.received(name, body, address: address, total: total)
    }

    /// Cancel everything and forget the plan. What is stored stays.
    func stop() {
      for transfer in transfers.values { transfer.cancel() }
      transfers = [:]
      plan = nil
    }
  }
#endif
