import Foundation
import Synchronization
import XVPBridge

/// What happens to a download, in this order.
enum Progressed: Sendable {
  case responded(Answer)
  case received(Data)
  case finished
  /// The text says to a developer why nobody may send the request, if it is not the address.
  case broke(XVPCause, String? = nil)
}

/// A download on its way. After a cancel it reports nothing that matters.
protocol Download: Sendable {
  func cancel()
}

/// Gets bytes from wherever they are.
///
/// Reports come on any thread, but one after the other.
protocol Downloader: Sendable {
  func start(_ fetch: Fetch, report: @escaping @Sendable (Progressed) -> Void) -> any Download
}

/// Sends each request to whoever has the bytes: a server, the disk or the application.
struct Loader: Downloader {
  /// The address that stands for bytes of the application.
  static let supplied = URL(string: "bytes:///media")!

  let source: URL
  let web: WebTransport
  var bytes: XVPByteSource?
  /// A download, which has everything that the player may ask for.
  var stored: StoredMedia?
  private let kept = KeptFile()

  init(source: URL, web: WebTransport) {
    self.source = source
    self.web = web
  }

  func start(_ fetch: Fetch, report: @escaping @Sendable (Progressed) -> Void) -> any Download {
    if let stored {
      return StoredDownload(fetch, report: report) { try stored.open(fetch.address) }
    }
    guard let url = URL(string: fetch.address) else { return Self.refuse(report) }
    switch url.scheme?.lowercased() {
    case "http", "https": return web.start(fetch, at: url, report: report)
    case "file" where mayRead(url):
      let kept = url == source ? self.kept : KeptFile()
      return StoredDownload(fetch, report: report) { try LocalFile(kept.open(url)) }
    case "bytes":
      guard let bytes else { return Self.refuse(report) }
      return StoredDownload(fetch, report: report) {
        try bytes.check()
        return bytes
      }
    default: return Self.refuse(report)
    }
  }

  /// A stream on the disk can name its own parts and nothing else on this device. A
  /// server can name no file at all.
  private func mayRead(_ url: URL) -> Bool {
    guard source.isFileURL else { return false }
    let own = source.resolvingSymlinksInPath().standardizedFileURL
    let wanted = url.resolvingSymlinksInPath().standardizedFileURL
    let folder = own.deletingLastPathComponent().pathComponents
    return wanted == own || wanted.pathComponents.starts(with: folder)
  }

  /// Come back once no canceled download reads a file any more.
  static func settle() async { await StoredDownload.settle() }

  private static func refuse(_ report: @Sendable (Progressed) -> Void) -> any Download {
    report(.broke(.refused))
    return Nothing()
  }

  private struct Nothing: Download {
    func cancel() {}
  }
}

/// Bytes that can be read at any place.
protocol ByteStore: Sendable {
  var length: UInt64 { get }
  /// Another version has other bytes. Empty if they never change.
  var version: String { get }
  /// Up to `count` bytes, and none only at the end.
  func bytes(at offset: UInt64, count: Int) throws -> Data
}

extension XVPByteSource: ByteStore {
  var version: String { "" }
}

/// Keeps the file of a source open while it plays, so that a viewer can rename or move it.
private final class KeptFile: Sendable {
  private let file = Mutex<OpenFile?>(nil)

  func open(_ url: URL) throws -> OpenFile {
    try file.withLock { file in
      if let file { return file }
      let opened = try OpenFile(url)
      file = opened
      return opened
    }
  }
}

/// A file that closes once nobody needs it any more.
final class OpenFile: Sendable {
  fileprivate let descriptor: Int32

  init(_ url: URL) throws {
    descriptor = open(url.path(percentEncoded: false), O_RDONLY | O_CLOEXEC)
    guard descriptor >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
  }

  deinit { close(descriptor) }
}

/// A file as it is now, read in parts. It is not mapped into memory, because a file that
/// shrinks or a disk that is pulled out would end the application.
struct LocalFile: ByteStore {
  let length: UInt64
  let version: String
  private let file: OpenFile

  init(_ file: OpenFile) throws {
    self.file = file
    var facts = stat()
    guard fstat(file.descriptor, &facts) == 0, facts.st_mode & S_IFMT == S_IFREG else {
      throw POSIXError(.EINVAL)
    }
    length = UInt64(facts.st_size)
    version = "\"\(facts.st_ino)-\(facts.st_size)-\(facts.st_mtimespec.tv_sec)\""
  }

  func bytes(at offset: UInt64, count: Int) throws -> Data {
    guard count > 0 else { return Data() }
    // The allocator keeps freed memory of this size for later, and it counts as used until
    // then. Pages of its own go back to the system at once.
    let pages = mmap(nil, count, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0)
    guard let pages, pages != MAP_FAILED else { throw POSIXError(.ENOMEM) }
    let read = pread(file.descriptor, pages, count, off_t(offset))
    guard read > 0 else {
      let error = errno
      munmap(pages, count)
      if read == 0 { return Data() }
      throw POSIXError(POSIXErrorCode(rawValue: error) ?? .EIO)
    }
    return Data(
      bytesNoCopy: pages, count: read, deallocator: .custom { pages, _ in munmap(pages, count) })
  }
}

/// Reads stored bytes and answers as a server would.
private final class StoredDownload: Download {
  private static let queue = DispatchQueue(
    label: "app.xvp.storage", qos: .userInitiated, attributes: .concurrent)
  private static let part = 512 * 1024
  private let isCancelled = Atomic(false)

  init(
    _ fetch: Fetch, report: @escaping @Sendable (Progressed) -> Void,
    open: @escaping @Sendable () throws -> any ByteStore
  ) {
    Self.queue.async { [self] in
      do {
        try read(fetch, from: open(), report: report)
      } catch let error as POSIXError where error.code == .ENOENT {
        report(.responded(Answer(status: 404)))
        report(.finished)
      } catch let error as POSIXError where error.code == .EACCES || error.code == .EPERM {
        report(.broke(.refused))
      } catch {
        report(.broke(.lost))
      }
    }
  }

  func cancel() { isCancelled.store(true, ordering: .relaxed) }

  static func settle() async {
    await withCheckedContinuation { done in
      queue.async(flags: .barrier) { done.resume() }
    }
  }

  private var isStopped: Bool { isCancelled.load(ordering: .relaxed) }

  private func read(
    _ fetch: Fetch, from store: any ByteStore, report: @Sendable (Progressed) -> Void
  ) throws {
    var answer = Answer(status: 200, length: Int64(clamping: store.length))
    answer.version = store.version
    answer.address = fetch.address
    answer.isNearby = true
    var next: UInt64 = 0
    var end = store.length
    if let range = fetch.range {
      guard range.lowerBound < store.length else {
        answer.status = 416
        answer.length = 0
        answer.range = "bytes */\(store.length)"
        report(.responded(answer))
        report(.finished)
        return
      }
      next = range.lowerBound
      end = min(range.upperBound, store.length - 1) + 1
      answer.status = 206
      answer.length = Int64(clamping: end - next)
      answer.range = "bytes \(next)-\(end - 1)/\(store.length)"
    }
    report(.responded(answer))
    while !fetch.isHeaderOnly, next < end {
      if isStopped { return }
      let count = Int(min(end - next, UInt64(Self.part)))
      let isStopped: @Sendable () -> Bool = { self.isStopped }
      let data = try XVPByteSource.$cancellation.withValue(isStopped) {
        try store.bytes(at: next, count: count)
      }
      guard !data.isEmpty, UInt64(data.count) <= end - next else { throw POSIXError(.EIO) }
      next += UInt64(data.count)
      report(.received(data))
    }
    report(.finished)
  }
}
