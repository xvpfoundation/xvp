import Foundation
import XVPBridge

/// A complete download, for the loader of a player.
///
/// The player asks for the addresses of the network, and this knows the files behind them.
final class StoredMedia: Sendable {
  /// The address that a player opens.
  let url: URL
  /// Whether it is a stream, and not one file.
  let isStream: Bool
  /// Whether it is still there.
  var isStored: Bool { map != nil }
  private let folder: URL
  private let map: Map?

  init(_ url: URL, in folder: URL) {
    self.url = url
    self.folder = folder
    // Without its files it is still no reason to ask a server.
    map = (try? Data(contentsOf: folder.appending(path: XVP_DOWNLOAD_STATE))).flatMap(Map.init)
    isStream = map.map { xvp_apple_v1_offline_is_stream($0.pointer) != 0 } ?? true
  }

  /// What a server would have at this address.
  func open(_ address: String) throws -> any ByteStore {
    guard let map else { throw POSIXError(.ENOENT) }
    guard let place = map.find(address, 0...0) else { throw POSIXError(.EACCES) }
    if !place.name.isEmpty { _ = try OpenFile(folder.appending(path: place.name)) }
    return Resource(media: self, address: address, length: place.total)
  }

  /// The bytes of a film, for every way to play it.
  func film() -> XVPByteSource? {
    let address = url.absoluteString
    guard !isStream, let length = map?.find(address, 0...0)?.total else { return nil }
    return XVPByteSource(length: length) {
      _ = try self.open(address)
    } read: {
      try self.bytes(of: address, at: $0, count: $1)
    }
  }

  /// Up to `count` bytes. The rest can be in the next file.
  private func bytes(of address: String, at offset: UInt64, count: Int) throws -> Data {
    guard count > 0, let place = map?.find(address, offset...(offset + UInt64(count) - 1)),
      !place.name.isEmpty
    else { return Data() }
    // Whoever reads has the answer of a server already, and that cannot turn into a 404.
    guard let file = try? OpenFile(folder.appending(path: place.name)) else {
      throw POSIXError(.EIO)
    }
    return try LocalFile(file).bytes(at: place.first, count: place.count)
  }

  private struct Resource: ByteStore {
    let media: StoredMedia
    let address: String
    let length: UInt64
    var version: String { "" }

    func bytes(at offset: UInt64, count: Int) throws -> Data {
      try media.bytes(of: address, at: offset, count: count)
    }
  }

  /// Nobody changes it, so any thread can ask it.
  private final class Map: @unchecked Sendable {
    let pointer: OpaquePointer

    init?(state: Data) {
      let opened = state.withUnsafeBytes { bytes in
        xvp_apple_v1_offline_open(
          bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count))
      }
      guard let opened else { return nil }
      pointer = opened
    }

    deinit { xvp_apple_v1_offline_close(pointer) }

    /// The file with the first of these bytes, and how many of them are there. No name if they
    /// are behind the end. Nil if the address is not part of the download.
    func find(
      _ address: String, _ range: ClosedRange<UInt64>
    ) -> (name: String, first: UInt64, count: Int, total: UInt64)? {
      withUnsafeTemporaryAllocation(of: CChar.self, capacity: Int(XVP_DOWNLOAD_NAME)) { name in
        let place = withBridged(address) {
          xvp_apple_v1_offline_find(
            pointer, $0, range.lowerBound, range.upperBound, name.baseAddress!)
        }
        guard place.known != 0 else { return nil }
        let text = XVPText(bytes: name.baseAddress, size: UInt(place.name))
        return (String(text), place.first, Int(clamping: place.count), place.total)
      }
    }
  }
}
