import Foundation
import XVPBridge

/// Saved positions for one finite edition. The application supplies a stable
/// opaque identifier and chooses whether and where to store the private data.
public struct XVPBookmarks: Sendable {
  /// One position that somebody saved.
  public struct Entry: Codable, Equatable, Sendable {
    /// Seconds from the start.
    public let position: TimeInterval
    /// A name for the viewer, in one line of up to 256 UTF-8 bytes.
    public let label: String
  }

  private struct Archive: Codable {
    let version: Int
    let mediaID: UUID
    let duration, position: Double
    let entries: [Entry]
  }

  private struct Point: Codable {
    let bits: UInt64
    let label: String
  }

  /// What the application calls this edition.
  public let mediaID: UUID
  /// Length of the edition in seconds.
  public let duration: TimeInterval
  /// At most 64 bookmarks, in the order of their positions.
  public private(set) var entries: [Entry]
  /// Where to go on, in seconds. Zero if nothing was saved, or if the viewer had reached the end.
  public let resumePosition: TimeInterval

  /// Reject a changed edition, malformed archive or oversized list. Completed
  /// media resumes at zero. Labels never become part of a playback event.
  public init(mediaID: UUID, duration: TimeInterval, restoring data: Data? = nil) throws {
    guard duration.isFinite, duration > 0 else { throw XVPError.seekUnavailable }
    self.mediaID = mediaID
    self.duration = duration
    guard let data else {
      entries = []
      resumePosition = 0
      return
    }
    guard data.count <= 65536,
      let archive = try? JSONDecoder().decode(Archive.self, from: data),
      archive.version == 1, archive.mediaID == mediaID, archive.entries.count <= 64
    else { throw XVPError.seekUnavailable }
    let position = xvp_apple_v1_saved_position(duration, archive.duration, archive.position)
    guard position >= 0 else { throw XVPError.seekUnavailable }
    let sorted = try Self.checked(archive.entries, duration: duration)
    guard sorted == archive.entries else { throw XVPError.seekUnavailable }
    entries = sorted
    resumePosition = position
  }

  /// Insert or rename a bookmark. At most 64 distinct positions and 256
  /// UTF-8 bytes per single-line label are accepted.
  public mutating func save(at position: TimeInterval, label: String) throws {
    guard label.utf8.count <= 256 else { throw XVPError.seekUnavailable }
    entries = try Self.checked(
      entries + [Entry(position: position, label: label)], duration: duration)
  }

  /// A stale menu cannot remove another entry after a rename or reorder.
  @discardableResult public mutating func remove(_ entry: Entry) -> Bool {
    guard let index = entries.firstIndex(of: entry) else { return false }
    entries.remove(at: index)
    return true
  }

  /// Encode the bookmarks and the position to go on from, for
  /// ``init(mediaID:duration:restoring:)``.
  ///
  /// - Throws: ``XVPError/seekUnavailable`` if the position is not in this edition.
  public func archive(resumingAt position: TimeInterval) throws -> Data {
    guard xvp_apple_v1_saved_position(duration, duration, position) >= 0 else {
      throw XVPError.seekUnavailable
    }
    return try JSONEncoder().encode(
      Archive(
        version: 1, mediaID: mediaID, duration: duration, position: position, entries: entries))
  }

  private static func checked(_ list: [Entry], duration: Double) throws -> [Entry] {
    let bytes = try JSONEncoder().encode(
      list.map { Point(bits: $0.position.bitPattern, label: $0.label) })
    let points = try bytes.withUnsafeBytes { raw -> [Point] in
      guard
        let result = xvp_apple_v1_bookmarks(
          duration, raw.bindMemory(to: UInt8.self).baseAddress, UInt(raw.count))
      else { throw XVPError.seekUnavailable }
      return try decodePayload([Point].self, result)
    }
    return points.map { Entry(position: Double(bitPattern: $0.bits), label: $0.label) }
  }
}

/// Explicit application metadata for one finite edition. Intervals include
/// the start and exclude the end. Titles and chapter names never trigger skips.
public struct XVPSkipMarkers: Sendable {
  /// A part that a viewer can skip.
  public struct Marker: Sendable, Equatable {
    /// What a viewer can skip.
    public enum Kind: Sendable {
      /// The opening of a film or an episode.
      case intro
      /// The names at the end.
      case credits
    }
    /// What the part is.
    public let kind: Kind
    /// Where the part begins, in seconds from the start of the presentation.
    public let start: TimeInterval
    /// Where the part is over, in seconds from the start of the presentation.
    public let end: TimeInterval
    public init(_ kind: Kind, start: TimeInterval, end: TimeInterval) {
      self.kind = kind
      self.start = start
      self.end = end
    }
  }

  /// Length of the presentation in seconds.
  public let duration: TimeInterval
  private let markers: [Marker]
  private let triples: [Double]

  /// Up to 32 ordered, non-overlapping intervals within the presentation.
  public init(_ markers: [Marker], duration: TimeInterval) throws {
    guard markers.count <= 32 else { throw XVPError.seekUnavailable }
    self.markers = markers
    self.duration = duration
    triples = markers.flatMap { [$0.start, $0.end, $0.kind == .intro ? 0.0 : 1.0] }
    guard index(at: 0) >= -1 else { throw XVPError.seekUnavailable }
  }

  private func index(at position: TimeInterval) -> Int {
    triples.withUnsafeBufferPointer {
      Int(xvp_apple_v1_marker(duration, position, $0.baseAddress, UInt(markers.count)))
    }
  }

  /// The part that a position in seconds is in. Nil if there is none.
  public func active(at position: TimeInterval) -> Marker? {
    let current = index(at: position)
    return markers.indices.contains(current) ? markers[current] : nil
  }
}
