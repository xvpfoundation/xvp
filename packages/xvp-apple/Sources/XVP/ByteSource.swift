import Foundation
import XVPBridge

/// A finite random-access source. Reads run synchronously on the Rust worker.
/// Return at most count bytes and throw on failure. Implement bounded reads,
/// since shutdown waits for an in-progress read to return.
public final class XVPByteSource: Sendable {
  /// Poll from inside a synchronous read to stop promptly on close or replacement.
  /// This is scoped to the current decoder worker, even if players share a source.
  /// Outside a custom read worker this returns true.
  public static var isReadCancelled: Bool {
    cancellation?() ?? (xvp_apple_v1_read_cancelled() != 0)
  }
  /// Set while a download of the pipeline reads, which does not run on a worker of Rust.
  @TaskLocal static var cancellation: (@Sendable () -> Bool)?

  /// Size of the source in bytes.
  public let length: UInt64
  private let read: @Sendable (UInt64, Int) throws -> Data
  /// Throws if the bytes are gone, while the player can still be told so.
  let check: @Sendable () throws -> Void

  public init(
    length: UInt64, read: @escaping @Sendable (_ offset: UInt64, _ count: Int) throws -> Data
  ) {
    self.length = length
    check = {}
    self.read = read
  }

  init(
    length: UInt64, check: @escaping @Sendable () throws -> Void,
    read: @escaping @Sendable (_ offset: UInt64, _ count: Int) throws -> Data
  ) {
    self.length = length
    self.check = check
    self.read = read
  }
  public convenience init(data: Data) {
    self.init(length: UInt64(data.count)) { offset, count in
      let start = data.startIndex + Int(offset)
      return data[start..<(start + count)]
    }
  }

  func bytes(at offset: UInt64, count: Int) throws -> Data { try read(offset, count) }

  @concurrent static func replay(_ worker: UInt64, limit: Int) async -> XVPByteSource? {
    guard !Task.isCancelled else { return nil }
    var data = Data(count: limit)
    let count = data.withUnsafeMutableBytes { bytes in
      xvp_apple_v1_replay(worker, bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count))
    }
    guard count > 0, count <= limit else { return nil }
    data.count = Int(count)
    return XVPByteSource(data: data)
  }

  func start(at position: Double, options: XVPOptions, text: XVPTextSource) -> UInt64 {
    let source = XVPCustomSource(
      context: Unmanaged.passRetained(self).toOpaque(), length: length,
      read: { context, offset, bytes, count in
        guard let context, let bytes, count > 0 else { return -1 }
        let source = Unmanaged<XVPByteSource>.fromOpaque(context).takeUnretainedValue()
        guard offset < source.length, UInt64(count) <= source.length - offset,
          let data = try? source.read(offset, Int(count)), !data.isEmpty, data.count <= Int(count)
        else { return -1 }
        data.copyBytes(to: bytes, count: data.count)
        return Int32(data.count)
      },
      release: { context in
        if let context { Unmanaged<XVPByteSource>.fromOpaque(context).release() }
      })
    return options.json.withCString { xvp_apple_v1_custom_text(source, position, $0, text) }
  }
}

enum PlaybackSource {
  case url(URL)
  case bytes(XVPByteSource)
  var url: URL? {
    if case .url(let url) = self { return url }
    return nil
  }
}
