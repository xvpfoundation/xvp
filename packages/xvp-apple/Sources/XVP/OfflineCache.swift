import Foundation
import XVPBridge

#if os(macOS)
  import Darwin
#endif

/// App-private, purgeable downloads of individual clear media files.
/// Use a distinct library name per account and opaque, nonsecret keys.
public struct XVPOfflineCache: Sendable {
  /// A file that is stored.
  public struct Entry: Equatable, Sendable {
    /// What the application calls the file.
    public let key: String
    /// Size of the file in bytes.
    public let bytes: Int
  }

  /// Why the cache could not do something.
  public enum Failure: Error, Equatable {
    /// The name of the library is not 1 to 64 lowercase letters, digits and hyphens, or a key is
    /// empty or longer than 256 UTF-8 bytes.
    case invalidIdentifier
    /// The limits have no room for a file, or allow more than 1024 files.
    case invalidQuota
    /// This library is downloading another file. On a Mac, another process can also be using it.
    case busy
    /// The server did not answer with one whole file that may be stored, or a selected track of it
    /// cannot be decoded.
    case rejected
    /// The file is larger than 64 MiB, or than the whole library may be.
    case tooLarge
    /// The list of the stored files, or one of the files, is damaged.
    case corruptIndex
  }

  private let library: Library

  public init(name: String, maxBytes: Int, maxEntries: Int = 32) throws {
    guard !name.isEmpty, name.utf8.count <= 64,
      name.utf8.allSatisfy({ (97...122).contains($0) || (48...57).contains($0) || $0 == 45 })
    else { throw Failure.invalidIdentifier }
    guard maxBytes > 0, (1...1024).contains(maxEntries) else { throw Failure.invalidQuota }
    library = Library(
      directory: URL.cachesDirectory.appending(path: "XVP/Offline/v1").appending(path: name),
      budget: maxBytes, capacity: maxEntries)
  }

  /// Most recently used first. The system can purge cached files.
  public func entries() async throws -> [Entry] {
    try await Disk.shared.edit(library) { rows in
      rows.map { Entry(key: $0.key, bytes: $0.bytes) }
    }
  }

  /// A snapshot remains playable after replacement or eviction.
  public func source(for key: String) async throws -> XVPByteSource? {
    try validate(key)
    let directory = library.directory
    return try await Disk.shared.edit(library) { rows in
      guard let i = rows.firstIndex(where: { $0.key == key }) else { return nil }
      let row = rows.remove(at: i)
      let data = try Data(contentsOf: row.url(in: directory), options: .mappedIfSafe)
      guard data.count == row.bytes else { throw Failure.corruptIndex }
      rows.insert(row, at: 0)
      return XVPByteSource(data: data)
    }
  }

  /// Delete the file with this key, and stop a download for it. It is no error if there is none.
  public func remove(_ key: String) async throws {
    try validate(key)
    try await Disk.shared.remove(library, key: key)
  }

  /// Delete every file of this library, and stop its download.
  public func removeAll() async throws {
    try await Disk.shared.remove(library, key: nil)
  }

  /// Fetch and probe before replacing anything. Returns evicted keys in
  /// order of previous use, excluding the previous version of this key.
  @discardableResult public func download(_ url: URL, for key: String) async throws -> [String] {
    try validate(key)
    return try await Disk.shared.download(self, url: url, key: key)
  }

  private func save(_ url: URL, key: String) async throws -> [String] {
    let staged = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer {
      try? FileManager.default.removeItem(at: staged)
    }
    let bytes = try await Self.fetch(url, to: staged, limit: min(library.budget, Self.fileLimit))
    let result = try await XVPMedia.probeDecoding(staged)
    let tracks = result.media.tracks.filter(\.selected)
    guard result.videoFrames + result.audioBuffers > 0,
      !tracks.contains(where: { $0.kind == .video }) || result.videoFrames > 0,
      !tracks.contains(where: { $0.kind == .audio }) || result.audioBuffers > 0
    else { throw Failure.rejected }
    let library = self.library
    return try await Disk.shared.publish(library) { rows in
      rows.removeAll { $0.key == key }
      let keep = rows.map { UInt32($0.bytes) }.withUnsafeBufferPointer {
        Int(
          xvp_apple_v1_offline_retain(
            UInt64(library.budget), UInt(library.capacity), UInt64(bytes),
            $0.baseAddress, UInt($0.count)))
      }
      guard keep >= 0 else { throw Failure.invalidQuota }
      let removed = rows.dropFirst(keep).map(\.key)
      let new = Record(key: key, bytes: bytes, id: UUID())
      try FileManager.default.moveItem(at: staged, to: new.url(in: library.directory))
      rows = [new] + rows.prefix(keep)
      return removed
    }
  }

  private static let fileLimit = 64 * 1024 * 1024

  private func validate(_ key: String) throws {
    guard !key.isEmpty, key.utf8.count <= 256 else { throw Failure.invalidIdentifier }
  }

  @concurrent private static func fetch(_ url: URL, to file: URL, limit: Int) async throws -> Int {
    try Task.checkCancellation()
    guard let host = url.host, !host.isEmpty, url.user == nil, url.password == nil,
      url.fragment == nil, url.scheme == "https" || (url.scheme == "http" && host == "127.0.0.1")
    else { throw XVPError.invalidSource }
    let configuration = URLSessionConfiguration.ephemeral
    configuration.httpCookieStorage = nil
    configuration.urlCredentialStorage = nil
    configuration.urlCache = nil
    configuration.timeoutIntervalForRequest = 15
    configuration.timeoutIntervalForResource = 300
    let session = URLSession(configuration: configuration)
    defer { session.invalidateAndCancel() }
    var request = URLRequest(url: url)
    request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
    let download = SingleFileRequest(request, in: session)
    guard let http = try await download.response() as? HTTPURLResponse, http.statusCode == 200,
      http.value(forHTTPHeaderField: "Content-Range") == nil,
      (http.value(forHTTPHeaderField: "Content-Encoding") ?? "identity").lowercased() == "identity",
      !(http.value(forHTTPHeaderField: "Cache-Control") ?? "").lowercased().contains("no-store")
    else { throw Failure.rejected }
    let declared = http.expectedContentLength
    guard declared <= limit else { throw Failure.tooLarge }
    try Data().write(to: file, options: .withoutOverwriting)
    let output = try FileHandle(forWritingTo: file)
    defer { try? output.close() }
    var count = 0
    for try await piece in download.pieces {
      count += piece.count
      guard count <= limit else { throw Failure.tooLarge }
      try output.write(contentsOf: piece)
    }
    try Task.checkCancellation()
    guard count > 0, declared < 0 || count == declared else { throw Failure.rejected }
    return count
  }

  private struct Library: Sendable {
    let directory: URL
    let budget: Int
    let capacity: Int
  }

  private struct Record: Codable, Equatable, Sendable {
    let key: String
    let bytes: Int
    let id: UUID
    func url(in root: URL) -> URL { root.appending(path: id.uuidString) }
  }

  // Share one commit queue across handles in this process. No network or
  // decoder work holds the queue. A crash can strand an unpublished UUID,
  // but the index always references one complete generation of each file.
  private actor Disk {
    static let shared = Disk()

    private var pending: [URL: (key: String, job: Task<[String], Error>)] = [:]

    func download(_ cache: XVPOfflineCache, url: URL, key: String) async throws -> [String] {
      try Task.checkCancellation()
      let root = cache.library.directory
      guard pending[root] == nil else { throw Failure.busy }
      let job = Task { try await cache.save(url, key: key) }
      pending[root] = (key, job)
      defer { pending[root] = nil }
      return try await withTaskCancellationHandler {
        do { return try await job.value } catch {
          if job.isCancelled { throw CancellationError() }
          throw error
        }
      } onCancel: {
        job.cancel()
      }
    }

    func remove(_ library: Library, key: String?) throws {
      try Task.checkCancellation()
      if let active = pending[library.directory], key == nil || key == active.key {
        active.job.cancel()
      }
      try edit(library) { rows in rows.removeAll { key == nil || $0.key == key } }
    }

    // A protected or inaccessible file is not a cache miss. Abort the
    // transaction before selecting victims if metadata cannot be read.
    private func size(_ file: URL) throws -> Int? {
      do {
        let info = try FileManager.default.attributesOfItem(atPath: file.path)
        guard info[.type] as? FileAttributeType == .typeRegular,
          let length = info[.size] as? NSNumber
        else { throw Failure.corruptIndex }
        return length.intValue
      } catch let error as CocoaError
        where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile
      {
        return nil
      }
    }

    // Keep an already probed file staged through brief contention. A busy
    // lock is reported before the edit closure can move the staged file.
    func publish(_ library: Library, _ body: @Sendable (inout [Record]) throws -> [String])
      async throws -> [String]
    {
      #if os(macOS)
        for delay in [2, 4, 8, 16, 32, 64, 128] {
          do { return try edit(library, body) } catch Failure.busy {
            try await Task.sleep(for: .milliseconds(delay))
          }
        }
      #endif
      return try edit(library, body)
    }

    func edit<Value: Sendable>(
      _ library: Library, _ body: @Sendable (inout [Record]) throws -> Value
    ) throws -> Value {
      try Task.checkCancellation()
      let root = library.directory
      let index = root.appending(path: "index.json")
      let fm = FileManager.default
      try fm.createDirectory(at: root, withIntermediateDirectories: true)
      #if os(macOS)
        // Separate Mac processes can share this cache. Hold the stable
        // directory, not the atomically replaced index, until orphan
        // cleanup finishes. Never wait for a lock on the actor executor.
        let fd = try root.withUnsafeFileSystemRepresentation { path in
          guard let path else { throw POSIXError(.EINVAL) }
          let descriptor = open(path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
          guard descriptor >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
          return descriptor
        }
        defer { _ = close(fd) }
        guard flock(fd, LOCK_EX | LOCK_NB) == 0 else {
          let code = errno
          if code == EWOULDBLOCK { throw Failure.busy }
          throw POSIXError(POSIXErrorCode(rawValue: code) ?? .EIO)
        }
      #endif
      let old: [Record]
      if try size(index) != nil {
        let handle = try FileHandle(forReadingFrom: index)
        defer { try? handle.close() }
        let limit = 2 * 1024 * 1024
        guard let data = try handle.read(upToCount: limit + 1), data.count <= limit,
          let records = try? JSONDecoder().decode([Record].self, from: data),
          records.count <= 1024, Set(records.map(\.key)).count == records.count,
          Set(records.map(\.id)).count == records.count,
          records.allSatisfy({
            !$0.key.isEmpty && $0.key.utf8.count <= 256 && (1...fileLimit).contains($0.bytes)
          })
        else { throw Failure.corruptIndex }
        old = records
      } else {
        old = []
      }
      var rows = try old.filter { try size($0.url(in: root)) == $0.bytes }
      let value = try body(&rows)
      do {
        try Task.checkCancellation()
        if rows != old { try JSONEncoder().encode(rows).write(to: index, options: .atomic) }
      } catch {
        let known = Set(old.map(\.id))
        for row in rows where !known.contains(row.id) { try? fm.removeItem(at: row.url(in: root)) }
        throw error
      }
      let keep = Set(rows.map(\.id))
      if let files = try? fm.contentsOfDirectory(atPath: root.path) {
        for file in files {
          let url = root.appending(path: file)
          if let id = UUID(uuidString: file), !keep.contains(id), (try? size(url)) != nil {
            try? fm.removeItem(at: url)
          }
        }
      }
      return value
    }
  }
}
