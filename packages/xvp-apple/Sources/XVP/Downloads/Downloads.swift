#if os(tvOS)
  /// Films and streams on the disk, to watch without a network.
  ///
  /// Apple TV has no storage that lasts: the system deletes the files of an application whenever
  /// it needs the room. So there are no downloads there.
  @available(tvOS, unavailable, message: "Apple TV has no storage that lasts.")
  @MainActor public final class Downloads {}
#else
  import Foundation
  import Observation
  #if os(iOS)
    import UIKit
  #endif

  /// Films and streams on the disk, to watch without a network.
  ///
  ///     let downloads = Downloads()
  ///     let item = downloads.add(url, title: "Sintel")
  ///     // Later, with or without a network:
  ///     try await player.open(item.source)
  ///
  /// It takes files, and HLS, DASH and Smooth Streaming on demand, clear or with AES-128. What is
  /// live or needs a licence fails with an error that says so. A stream is stored in one quality.
  ///
  /// Make one when the application starts, and keep it. The system goes on with its requests
  /// while the application sleeps, and also after the system has ended it. The next ``Downloads``
  /// with the same name knows all items again. For news of the system while the application is
  /// in the background, pass on its events:
  ///
  ///     WindowGroup { … }
  ///       .backgroundTask(.urlSession(downloads.sessionIdentifier)) {
  ///         await downloads.handleBackgroundEvents()
  ///       }
  ///
  /// The files are in Application Support and are no part of a backup.
  @MainActor @Observable public final class Downloads {
    /// The oldest first, which is also the order in which they load.
    public private(set) var items: [Item]

    /// Whether downloads may use mobile data and other networks that cost something, or that
    /// the viewer wants to spare. Without this they wait for another one.
    public var allowsExpensiveNetworkAccess: Bool {
      didSet {
        guard allowsExpensiveNetworkAccess != oldValue else { return }
        worker.perform { [allows = allowsExpensiveNetworkAccess] in $0.setAllowsExpensive(allows) }
      }
    }

    /// The identifier of the background session, for the system.
    public nonisolated let sessionIdentifier: String

    @ObservationIgnored let worker: DownloadWorker
    @ObservationIgnored let base: URL
    @ObservationIgnored let prepareRequest: RequestPreparation?
    #if os(iOS)
      @ObservationIgnored private var observers: [any NSObjectProtocol] = []
    #endif

    /// Finds the items from earlier, and goes on with those that are not complete.
    ///
    /// - Parameters:
    ///   - name: Tells several of them in one application apart. Only one with the same name
    ///     works at a time. The next one waits until the last one is gone.
    ///   - allowsExpensiveNetworkAccess: See ``allowsExpensiveNetworkAccess``.
    ///   - prepareRequest: Changes each request before it is sent, for example to sign it. The
    ///     requests can wait for a network, and what they carry also goes where a server leads
    ///     them. None of it is written into the files of a download.
    public convenience init(
      named name: String = "Downloads", allowsExpensiveNetworkAccess: Bool = false,
      prepareRequest: RequestPreparation? = nil
    ) {
      let identifier = "app.xvp.downloads.\(name)"
      let configuration = URLSessionConfiguration.background(withIdentifier: identifier)
      // Applications on a Mac share the folder.
      let owner = Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName
      let base = URL.applicationSupportDirectory
        .appending(components: owner, "XVP", name, directoryHint: .isDirectory)
      self.init(
        in: base, configuration: configuration,
        allowsExpensiveNetworkAccess: allowsExpensiveNetworkAccess,
        prepareRequest: prepareRequest)
    }

    init(
      in base: URL, configuration: URLSessionConfiguration,
      allowsExpensiveNetworkAccess: Bool = false, prepareRequest: RequestPreparation? = nil
    ) {
      self.base = base
      self.prepareRequest = prepareRequest
      self.allowsExpensiveNetworkAccess = allowsExpensiveNetworkAccess
      sessionIdentifier = configuration.identifier ?? ""
      // The last one with this name can still have something to write down.
      SessionLine.settle(sessionIdentifier)
      let records = DownloadFolder.all(in: base)
      configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
      configuration.urlCache = nil
      worker = DownloadWorker(
        records, in: base, configuration: configuration,
        allowsExpensive: allowsExpensiveNetworkAccess, prepare: prepareRequest)
      items = []
      items = records.map { Item($0, of: self) }
      let reports = worker.reports
      Task { [weak self] in
        for await report in reports { self?.receive(report) }
      }
      #if os(iOS)
        observeSleep()
      #endif
    }

    isolated deinit {
      worker.perform { $0.close() }
      #if os(iOS)
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
      #endif
    }

    /// Download what is at an address.
    ///
    /// An item with the same `id` goes on instead, with this address. So an address with a token
    /// that has ended can be given again, and finds what is stored.
    ///
    /// - Parameters:
    ///   - id: What the application calls it. The address, unless you say something else.
    ///   - title: To show in a list. It is stored as well.
    ///   - options: What to store of a stream. The options of an item do not change any more.
    @discardableResult public func add(
      _ url: URL, id: String? = nil, title: String? = nil, options: Options = Options()
    ) -> Item {
      let id = id ?? url.absoluteString
      if let item = items.first(where: { $0.id == id }) {
        item.resume(with: url)
        return item
      }
      let record = DownloadRecord(id: id, title: title, options: options, url: url, address: url)
      let item = Item(record, of: self)
      items.append(item)
      worker.perform { $0.add(record) }
      return item
    }

    /// Take the events for ``sessionIdentifier`` that the system starts the application for.
    /// Returns when the application may sleep again.
    public func handleBackgroundEvents() async { await worker.handleEvents() }

    func remove(_ item: Item) {
      items.removeAll { $0 === item }
      worker.perform { [folder = item.record.folder] in $0.remove(folder) }
    }

    private func receive(_ report: DownloadWorker.Report) {
      items.first { $0.record.folder == report.folder }?.receive(report)
    }

    #if os(iOS)
      /// Give the system many requests before the application sleeps, and few while it is there.
      private func observeSleep() {
        let center = NotificationCenter.default
        let sleep = center.addObserver(
          forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: nil
        ) { [worker] _ in
          ProcessInfo.processInfo.performExpiringActivity(withReason: "Downloads") { isOver in
            guard !isOver else { return }
            let done = DispatchSemaphore(value: 0)
            Task {
              await worker.setAsleep(true)
              await worker.rest()
              done.signal()
            }
            // The system ends an application that does not come back from this.
            _ = done.wait(timeout: .now() + 20)
          }
        }
        let wake = center.addObserver(
          forName: UIApplication.willEnterForegroundNotification, object: nil, queue: nil
        ) { [worker] _ in worker.perform { $0.setAsleep(false) } }
        observers = [sleep, wake]
      }
    #endif
  }

  extension Downloads {
    /// What to store of a stream. A file is always stored as it is.
    public struct Options: Codable, Hashable, Sendable {
      /// The largest height of the picture. If the stream has only larger ones, it is the
      /// smallest of them. Nil for the best that this device can play.
      public var maximumHeight: Int?
      /// Languages of the sound, such as `en`. Each one that the stream has is stored. Empty
      /// for the one that a player would choose.
      public var audioLanguages: [String]
      /// Languages of the subtitles. Forced ones come with the sound in any case.
      public var subtitleLanguages: [String]
      /// Whether to take HDR if the stream has it.
      public var prefersHighDynamicRange: Bool

      public init(
        maximumHeight: Int? = 720, audioLanguages: [String] = [],
        subtitleLanguages: [String] = [], prefersHighDynamicRange: Bool = false
      ) {
        self.maximumHeight = maximumHeight
        self.audioLanguages = audioLanguages
        self.subtitleLanguages = subtitleLanguages
        self.prefersHighDynamicRange = prefersHighDynamicRange
      }
    }

    /// One film or stream.
    @MainActor @Observable public final class Item: Identifiable {
      /// What a download is doing.
      public enum State: Equatable, Sendable {
        /// For a network that it may use. It goes on by itself.
        case waiting
        /// Its files are on the way.
        case running
        /// Stopped by ``Item/pause()``. ``Item/resume()`` goes on.
        case paused
        /// ``Item/source`` plays from the disk.
        case finished
        /// ``Item/resume()`` tries again. Everything that is stored stays.
        case failed(DownloadError)
      }

      /// What the application calls it. The address, if it did not say.
      public nonisolated let id: String
      /// To show in a list. Nil if the application gave none.
      public nonisolated let title: String?
      /// Where it comes from.
      public private(set) var url: URL
      /// What it is doing now.
      public private(set) var state: State
      /// From 0 to 1. It never goes back.
      public private(set) var progress: Double
      /// Bytes that are on the disk or have arrived.
      public private(set) var receivedBytes: Int64
      /// Bytes that there will be. Nil until that is known. For many streams this is a guess
      /// that gets better.
      public private(set) var totalBytes: Int64?

      @ObservationIgnored let record: DownloadRecord
      @ObservationIgnored let folder: DownloadFolder
      @ObservationIgnored private let prepareRequest: RequestPreparation?
      @ObservationIgnored private weak var downloads: Downloads?
      @ObservationIgnored private var order = 0

      init(_ record: DownloadRecord, of downloads: Downloads) {
        self.record = record
        self.downloads = downloads
        folder = DownloadFolder(record, in: downloads.base)
        prepareRequest = downloads.prepareRequest
        id = record.id
        title = record.title
        url = record.address
        state = State(record.phase)
        progress = record.progress.fraction
        receivedBytes = Int64(clamping: record.progress.bytes)
        totalBytes = record.progress.total.map(Int64.init(clamping:))
      }

      /// Stop for now. What is stored stays, also in the next process.
      public func pause() {
        guard state == .running || state == .waiting else { return }
        state = .paused
        order += 1
        tell { [folder = record.folder, order] in $0.pause(folder, order: order) }
      }

      /// Go on after a pause or a failure.
      public func resume() { resume(with: url) }

      func resume(with url: URL) {
        guard state != .finished, url != self.url || !isRunning else { return }
        self.url = url
        if !isRunning { state = .running }
        order += 1
        tell { [folder = record.folder, order] in
          $0.resume(folder, address: url, order: order)
        }
      }

      /// Stop it and delete its files. A player that has it open cannot go on.
      public func remove() { downloads?.remove(self) }

      /// What to give to a ``Player``. Once the item is ``State/finished`` it plays from the
      /// disk and never asks a server. Until then it plays from the network. A source from that
      /// time finds the files as well, if the item is complete when the player opens it.
      public var source: MediaSource {
        if state == .finished { return MediaSource(media) }
        var source = MediaSource(url)
        source.prepareRequest = prepareRequest
        source.download = {
          guard self.state == .finished else { return nil }
          let media = self.media
          // Somebody can have removed it since. Then the network has it.
          return media.isStored ? media : nil
        }
        return source
      }

      private var media: StoredMedia { StoredMedia(record.url, in: folder.media) }

      private var isRunning: Bool { state == .running || state == .waiting }

      private func tell(_ work: @escaping @Sendable (isolated DownloadWorker) -> Void) {
        downloads?.worker.perform(work)
      }

      func receive(_ report: DownloadWorker.Report) {
        // It can be older than what the application wanted last.
        guard report.order == order else { return }
        switch report.content {
        case .state(let state): self.state = state
        case .progress(let progress):
          self.progress = progress.fraction
          receivedBytes = Int64(clamping: progress.bytes)
          totalBytes = progress.total.map(Int64.init(clamping:))
        }
      }
    }
  }
#endif
