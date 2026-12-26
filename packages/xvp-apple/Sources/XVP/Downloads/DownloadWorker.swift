#if !os(tvOS)
  import Foundation
  import Network
  import XVPBridge

  /// Carries out what Rust wants for the downloads of an application.
  ///
  /// Its executor is the queue on which the system reports, because a file that has arrived
  /// has to be moved before the report returns.
  actor DownloadWorker {
    /// Something for the main actor.
    struct Report: Sendable {
      enum Content: Sendable {
        case state(Downloads.Item.State)
        case progress(DownloadProgress)
      }
      let folder: UUID
      /// The last order that this follows.
      let order: Int
      let content: Content
    }

    /// How many requests the system has at once. While the application runs these are few, so
    /// that a pause loses little. Without the application only those that the system has already
    /// go on, so before that it gets many.
    private enum Window {
      static let near = 16, far = 500
    }

    private let queue = DispatchSerialQueue(label: "app.xvp.downloads", qos: .utility)
    nonisolated var unownedExecutor: UnownedSerialExecutor { queue.asUnownedSerialExecutor() }

    /// Everything that the application should know, in order. It has one listener.
    nonisolated let reports: AsyncStream<Report>
    private let reporter: AsyncStream<Report>.Continuation

    private let base: URL
    private let prepare: RequestPreparation?
    private let configuration: URLSessionConfiguration
    /// Nil until an older one with the same identifier is gone.
    private(set) var session: URLSession?
    private var isClosed = false
    /// The oldest first, which is also the order in which they load.
    private var jobs: [DownloadJob] = []
    /// Whether the system said what it still has from an earlier process.
    private var isKnown = false
    /// Tasks that ended before that.
    private var over: Set<Int> = []
    private var window = Window.near
    private var allowsExpensive: Bool
    private let monitor = NWPathMonitor()
    private var path: NWPath?
    /// Whether there is no network that the downloads may use.
    private var isOffline = false
    private let alarm: any DispatchSourceTimer
    private var isAwake = false
    private var tellsSoon = false
    /// Requests that the application changes at the moment.
    private var preparing = 0
    private var hasDelivered = false
    private var forEvents: [CheckedContinuation<Void, Never>] = []
    private var forRest: [CheckedContinuation<Void, Never>] = []

    init(
      _ records: [DownloadRecord], in base: URL, configuration: URLSessionConfiguration,
      allowsExpensive: Bool, prepare: RequestPreparation?
    ) {
      (reports, reporter) = AsyncStream.makeStream()
      self.base = base
      self.configuration = configuration
      self.allowsExpensive = allowsExpensive
      self.prepare = prepare
      jobs = records.map { DownloadJob($0, in: base) }
      alarm = DispatchSource.makeTimerSource(queue: queue)
      // This comes before anything else that the queue will do.
      perform { $0.start() }
      if let identifier = configuration.identifier {
        SessionLine.enter(identifier, on: queue) { [weak self] in
          guard let self else { return SessionLine.leave(identifier) }
          assumeIsolated { $0.isClosed ? SessionLine.leave(identifier) : $0.connect() }
        }
      } else {
        perform { $0.connect() }
      }
    }

    private func start() {
      DownloadFolder.prepare(base)
      alarm.setEventHandler { [weak self] in self?.assumeIsolated { $0.wake() } }
      alarm.activate()
      monitor.pathUpdateHandler = { [weak self] path in
        self?.assumeIsolated { $0.moved(to: path) }
      }
      monitor.start(queue: queue)
    }

    private func connect() {
      let listener = SessionListener { [weak self] event in
        self?.assumeIsolated { $0.receive(event) }
      }
      let calls = OperationQueue()
      calls.underlyingQueue = queue
      calls.maxConcurrentOperationCount = 1
      let session = URLSession(
        configuration: configuration, delegate: listener, delegateQueue: calls)
      self.session = session
      session.getAllTasks { [weak self] tasks in self?.perform { $0.adopt(tasks) } }
    }

    /// Everything sent this way happens in the order of the calls, which tasks do not promise.
    nonisolated func perform(_ work: @escaping @Sendable (isolated DownloadWorker) -> Void) {
      queue.async { self.assumeIsolated(work) }
    }

    // MARK: What the application wants

    func add(_ record: DownloadRecord) {
      let job = DownloadJob(record, in: base)
      jobs.append(job)
      run(job)
    }

    func pause(_ folder: UUID, order: Int) {
      guard let job = job(folder) else { return }
      job.order = order
      // It can have come to its end in the meantime.
      settle(job, job.isRunning ? .paused : job.record.phase)
    }

    /// Go on, perhaps with another address.
    func resume(_ folder: UUID, address: URL?, order: Int) {
      guard let job = job(folder) else { return }
      job.order = order
      guard job.record.phase != .finished else { return settle(job, .finished) }
      if let address, address != job.record.address {
        job.record.address = address
        job.record.isRenewed = true
        job.renew()
      }
      run(job)
    }

    func remove(_ folder: UUID) {
      guard let place = jobs.firstIndex(where: { $0.record.folder == folder }) else { return }
      let job = jobs.remove(at: place)
      job.stop()
      job.folder.remove()
      wake()
    }

    func setAllowsExpensive(_ allows: Bool) {
      allowsExpensive = allows
      if let path { moved(to: path) }
      // The requests that the system has are bound to what was allowed before.
      for job in jobs where job.isRunning {
        job.stop()
        if isKnown { job.begin() }
      }
      wake()
    }

    /// The application sleeps soon, or is back.
    func setAsleep(_ isAsleep: Bool) {
      window = isAsleep ? Window.far : Window.near
      wake()
    }

    /// Come back once the system has told what became of its tasks and has new ones.
    func handleEvents() async {
      setAsleep(true)
      if hasDelivered {
        hasDelivered = false
      } else {
        await withTaskCancellationHandler {
          await withCheckedContinuation { forEvents.append($0) }
        } onCancel: {
          perform { $0.endEvents() }
        }
      }
      await rest()
    }

    /// Come back once the system has every request that there is room for.
    func rest() async {
      if isAwake || preparing > 0 { await withCheckedContinuation { forRest.append($0) } }
    }

    /// Stop everything. The files stay, and the next process or worker goes on.
    func close() {
      isClosed = true
      for job in jobs { job.stop() }
      jobs = []
      session?.invalidateAndCancel()
      session = nil
      monitor.cancel()
      alarm.cancel()
      reporter.finish()
      endEvents()
      isAwake = false
      endRest()
    }

    private func job(_ folder: UUID) -> DownloadJob? {
      jobs.first { $0.record.folder == folder }
    }

    // MARK: Step by step

    private func run(_ job: DownloadJob) {
      job.record.phase = .running
      do {
        try job.folder.save(job.record)
      } catch {
        return fail(job, error)
      }
      if isKnown, !job.hasBegun { job.begin() }
      tell(job, .state(isOffline ? .waiting : .running))
      wake()
    }

    /// Ask everybody for the next steps soon.
    private func wake() {
      guard !isAwake else { return }
      isAwake = true
      perform { $0.advance() }
    }

    private func advance() {
      isAwake = false
      var due = UInt64.max
      // The system takes a while for each task, and others have something to say in between.
      var budget = 32
      for job in jobs where job.isRunning {
        while budget > 0, hasRoom(for: job) {
          guard let (step, start) = next(of: job) else {
            due = min(due, job.due)
            break
          }
          budget -= 1
          carryOut(step, of: job, from: start)
        }
      }
      if budget == 0 {
        wake()
      } else if due < .max {
        alarm.schedule(deadline: .now() + .nanoseconds(Int(due) - Int(PlayerCore.now())))
      }
      // Nobody has to see an old download start at zero.
      if jobs.contains(where: { $0.isRunning && $0.told == nil && $0.measure() != nil }) {
        tellProgress()
      } else {
        tellSoon()
      }
      endRest()
    }

    /// The first download gets what it wants, and each of the others at least something.
    private func hasRoom(for job: DownloadJob) -> Bool {
      job.transfers.isEmpty || jobs.reduce(0) { $0 + $1.transfers.count } < window
    }

    /// The next step, and the time to begin with it if that is later.
    private func next(of job: DownloadJob) -> (DownloadStep, Date?)? {
      let now = PlayerCore.now()
      if let step = job.next(at: now) { return (step, nil) }
      // Nobody hears the alarm while the application sleeps, but the system can wait as well.
      let due = job.due
      guard window == Window.far, due < .max, let step = job.next(at: max(due, now)) else {
        return nil
      }
      return (step, Date(timeIntervalSinceNow: Double(max(due, now) - now) / 1e9))
    }

    private func carryOut(_ step: DownloadStep, of job: DownloadJob, from start: Date?) {
      switch step {
      case .load(let errand):
        guard !errand.isFile || job.fits() else { return fail(job, POSIXError(.ENOSPC)) }
        load(errand, for: job, from: start)
      case .write(let name, let data):
        do {
          try job.folder.write(data, as: name)
          guard name == XVP_DOWNLOAD_STATE, job.record.isRenewed else { return }
          job.record.isRenewed = false
          try job.folder.save(job.record)
        } catch {
          fail(job, error)
        }
      case .delete(let name): job.folder.delete(name)
      case .failed(let failure): settle(job, .failed(failure))
      case .done: settle(job, .finished)
      }
    }

    private func load(_ errand: Errand, for job: DownloadJob, from start: Date?) {
      let name = errand.name
      let ticket = Ticket(errand, in: job.record.folder, allowsExpensive: allowsExpensive)
      job.transfers[name] = DownloadJob.Transfer(ticket: ticket, start: start)
      guard let url = URL(string: errand.fetch.address) else { return end(name, of: job, .refused) }
      var request = WebTransport().request(errand.fetch, at: url)
      request.allowsExpensiveNetworkAccess = allowsExpensive
      request.allowsConstrainedNetworkAccess = allowsExpensive
      guard let prepare else { return send(request, ticket, for: job) }
      preparing += 1
      job.transfers[name]?.preparation = Task {
        let result: Result<URLRequest, any Error>
        do {
          result = .success(try await prepare(request, RequestPurpose(errand.fetch.reason)))
        } catch {
          result = .failure(error)
        }
        preparing -= 1
        defer { endRest() }
        // Somebody stopped this in the meantime, and perhaps began anew.
        guard !Task.isCancelled else { return }
        switch result {
        case .success(let request): send(request, ticket, for: job)
        // The application can have asked a server for a token.
        case .failure(let error as URLError): end(name, of: job, XVPCause(error))
        case .failure: end(name, of: job, .refused)
        }
      }
    }

    private func send(_ request: URLRequest, _ ticket: Ticket, for job: DownloadJob) {
      // A background session ends the process for any other address.
      guard let session, ["http", "https"].contains(request.url?.scheme?.lowercased()) else {
        return end(ticket.name, of: job, .refused)
      }
      let task = session.downloadTask(with: request)
      task.taskDescription = ticket.text
      task.earliestBeginDate = job.transfers[ticket.name]?.start
      if let range = ticket.range { task.countOfBytesClientExpectsToReceive = Int64(range.count) }
      job.transfers[ticket.name]?.task = task
      task.resume()
    }

    /// A request did not come to its end.
    private func end(_ name: String, of job: DownloadJob, _ cause: XVPCause) {
      job.transfers[name] = nil
      job.broke(name, cause)
      wake()
    }

    private func fail(_ job: DownloadJob, _ error: any Error) {
      let code = error.meansFullDisk ? "space" : "storage"
      settle(job, .failed(CoreFailure(code: code, message: "", status: nil)))
    }

    private func settle(_ job: DownloadJob, _ phase: DownloadRecord.Phase) {
      job.measure()
      job.record.phase = phase
      job.stop()
      // On a full disk the old record stays, and the next process tries again.
      try? job.folder.save(job.record)
      tell(job, .progress(job.record.progress))
      tell(job, .state(Downloads.Item.State(phase)))
      wake()
    }

    // MARK: What the system says

    /// These come from an earlier process.
    func adopt(_ tasks: [URLSessionTask]) {
      isKnown = true
      for task in tasks where task.state != .canceling && !over.contains(task.taskIdentifier) {
        let ticket = Ticket(task)
        let job = ticket.flatMap { job($0.folder) }
        // Its record cannot be read now, but perhaps by the next process.
        if job == nil, let ticket, DownloadFolder.hasRecord(ticket.folder, in: base) { continue }
        // What is loaded already costs nothing any more.
        let isAllowed = task.state == .completed || ticket?.allowsExpensive == allowsExpensive
        if let ticket, ticket.isFile, isAllowed, let job, job.isRunning,
          job.transfers[ticket.name] == nil
        {
          job.transfers[ticket.name] = DownloadJob.Transfer(ticket: ticket, task: task)
        } else {
          task.cancel()
        }
      }
      over = []
      for job in jobs where job.isRunning { job.begin() }
      wake()
    }

    func receive(_ event: SessionEvent) {
      switch event {
      case .wrote(let task, let bytes): wrote(bytes, by: task)
      case .loaded(let task, let file): loaded(file, by: task)
      case .completed(let task, let error): completed(task, error)
      case .delivered:
        hasDelivered = forEvents.isEmpty
        endEvents()
      }
    }

    /// Whom a task is for, unless nobody waits for it any more.
    private func owner(of task: URLSessionTask) -> (job: DownloadJob, ticket: Ticket)? {
      guard let ticket = Ticket(task), let job = job(ticket.folder),
        job.transfers[ticket.name]?.task?.taskIdentifier == task.taskIdentifier
      else { return nil }
      return (job, ticket)
    }

    private func wrote(_ bytes: Int64, by task: URLSessionTask) {
      guard let (job, ticket) = owner(of: task) else { return }
      job.transfers[ticket.name]?.arrived = bytes
      tellSoon()
      // A server can give everything and not the part that was asked for. A file is no use then,
      // but a text only has to be short enough.
      let limit =
        ticket.isFile ? ticket.range.map { Int64($0.count) } ?? .max : DownloadPlan.readLimit
      guard max(bytes, task.countOfBytesExpectedToReceive) > limit else { return }
      task.cancel()
      job.transfers[ticket.name] = nil
      if ticket.isFile {
        job.refused(ticket.name, Answer(status: 200))
      } else {
        job.received(ticket.name, Data(), address: "", total: -1)
      }
      wake()
    }

    private func loaded(_ file: URL, by task: URLSessionTask) {
      guard let (job, ticket) = owner(of: task) else { return }
      guard let answer = (task.response as? HTTPURLResponse).map(Answer.init) else {
        return end(ticket.name, of: job, .refused)
      }
      job.transfers[ticket.name] = nil
      let bytes = file.length
      let verdict = DownloadPlan.judge(
        answer, range: ticket.range, bytes: bytes, isFile: ticket.isFile)
      if !verdict.isGood {
        job.refused(ticket.name, answer)
      } else if ticket.isFile {
        do {
          try job.folder.keep(file, as: ticket.name)
        } catch {
          return fail(job, error)
        }
        job.stored(ticket.name, bytes: bytes, total: verdict.total)
      } else {
        let body = (try? Data(contentsOf: file)) ?? Data()
        job.received(ticket.name, body, address: answer.address, total: verdict.total)
      }
      wake()
    }

    private func completed(_ task: URLSessionTask, _ error: (any Error)?) {
      if !isKnown { over.insert(task.taskIdentifier) }
      guard let (job, ticket) = owner(of: task) else { return }
      if let error, error.meansFullDisk { return fail(job, error) }
      end(ticket.name, of: job, error.map(XVPCause.init) ?? .lost)
    }

    private func endEvents() {
      for waiting in forEvents { waiting.resume() }
      forEvents = []
    }

    private func endRest() {
      guard !isAwake, preparing == 0 else { return }
      for waiting in forRest { waiting.resume() }
      forRest = []
    }

    private func moved(to path: NWPath) {
      self.path = path
      let costs = path.isExpensive || path.isConstrained
      let isOffline = path.status != .satisfied || (costs && !allowsExpensive)
      guard isOffline != self.isOffline else { return }
      self.isOffline = isOffline
      for job in jobs where job.isRunning { tell(job, .state(isOffline ? .waiting : .running)) }
    }

    // MARK: What the application hears

    private func tell(_ job: DownloadJob, _ content: Report.Content) {
      reporter.yield(Report(folder: job.record.folder, order: job.order, content: content))
    }

    /// The system reports every few packets. Nobody sees more than some steps in a second.
    private func tellSoon() {
      guard !tellsSoon else { return }
      tellsSoon = true
      queue.asyncAfter(deadline: .now() + .milliseconds(100)) {
        self.assumeIsolated { $0.tellProgress() }
      }
    }

    private func tellProgress() {
      tellsSoon = false
      for job in jobs where job.isRunning {
        guard let progress = job.measure(), progress != job.told else { continue }
        job.told = progress
        tell(job, .progress(progress))
      }
    }
  }

  extension Downloads.Item.State {
    init(_ phase: DownloadRecord.Phase) {
      self =
        switch phase {
        case .running: .running
        case .paused: .paused
        case .finished: .finished
        case .failed(let failure): .failed(DownloadError(failure))
        }
    }
  }

  extension Error {
    /// Whether this is about a disk without room, whoever says it.
    fileprivate var meansFullDisk: Bool {
      let error = self as NSError
      switch (error.domain, error.code) {
      case (NSPOSIXErrorDomain, Int(ENOSPC)), (NSPOSIXErrorDomain, Int(EDQUOT)),
        (NSCocoaErrorDomain, NSFileWriteOutOfSpaceError):
        return true
      default: return error.underlyingErrors.contains { $0.meansFullDisk }
      }
    }
  }
#endif
