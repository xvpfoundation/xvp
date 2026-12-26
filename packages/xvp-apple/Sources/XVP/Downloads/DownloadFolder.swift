#if !os(tvOS)
  import Foundation

  /// What a download is, as it is written next to its files.
  struct DownloadRecord: Codable, Sendable {
    enum Phase: Codable, Equatable, Sendable {
      case running, paused, finished
      case failed(CoreFailure)
    }

    /// The name of its folder.
    var folder = UUID()
    let id: String
    let title: String?
    let options: Downloads.Options
    /// The address that a player opens, whatever the current one is.
    let url: URL
    /// The address to load from.
    var address: URL
    /// Whether the state of the plan knows only an older address yet.
    var isRenewed = false
    var added = Date.now
    var phase = Phase.running
    /// The last that the application heard. It is written with each change of the phase.
    var progress = DownloadProgress()
  }

  /// Where the files of one download are.
  ///
  /// A file has its name only when all of it is there. The record comes first and goes first,
  /// so a folder without one belongs to nobody.
  struct DownloadFolder: Sendable {
    private static let record = "item.json"
    /// No file of a download has a name like this.
    private static let temporary = "new_file"

    private let root: URL
    /// What Rust knows. Nothing else is in there.
    var media: URL { root.appending(path: "media", directoryHint: .isDirectory) }

    init(_ record: DownloadRecord, in base: URL) {
      root = base.appending(path: record.folder.uuidString, directoryHint: .isDirectory)
    }

    /// Make the folder for all downloads. Whoever restores a backup can download them again.
    static func prepare(_ base: URL) {
      try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
      #if os(iOS)
        // The application can protect its files more than this. But the system loads while the
        // device is locked, and everything new in here gets what the folder has.
        try? FileManager.default.setAttributes(
          [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
          ofItemAtPath: base.path(percentEncoded: false))
      #endif
      var base = base
      var values = URLResourceValues()
      values.isExcludedFromBackup = true
      try? base.setResourceValues(values)
    }

    /// All downloads, the oldest first. What a removal left behind goes now.
    static func all(in base: URL) -> [DownloadRecord] {
      let files = FileManager.default
      let folders = try? files.contentsOfDirectory(at: base, includingPropertiesForKeys: nil)
      var records: [DownloadRecord] = []
      for folder in folders ?? [] where UUID(uuidString: folder.lastPathComponent) != nil {
        let file = folder.appending(path: record)
        if let data = try? Data(contentsOf: file) {
          // A later version can have written it. Then it is not for this one to delete.
          let record = try? JSONDecoder().decode(DownloadRecord.self, from: data)
          if let record { records.append(record) }
        } else if !files.fileExists(atPath: file.path(percentEncoded: false)) {
          try? files.removeItem(at: folder)
        }
      }
      return records.sorted { $0.added < $1.added }
    }

    /// Whether there is a record, even if nobody can read it now.
    static func hasRecord(_ folder: UUID, in base: URL) -> Bool {
      let file = base.appending(components: folder.uuidString, record)
      return FileManager.default.fileExists(atPath: file.path(percentEncoded: false))
    }

    func save(_ record: DownloadRecord) throws {
      try FileManager.default.createDirectory(at: media, withIntermediateDirectories: true)
      try write(JSONEncoder().encode(record), to: root.appending(path: Self.record))
    }

    func write(_ data: Data, as name: String) throws {
      try write(data, to: media.appending(path: name))
    }

    /// Take over a file that is complete.
    func keep(_ file: URL, as name: String) throws {
      let new = root.appending(path: Self.temporary)
      try? FileManager.default.removeItem(at: new)
      do {
        // This copies if the file is on another disk.
        try FileManager.default.moveItem(at: file, to: new)
        try rename(new, to: media.appending(path: name))
      } catch {
        // Half a copy takes room that is needed.
        try? FileManager.default.removeItem(at: new)
        throw error
      }
    }

    func delete(_ name: String) {
      try? FileManager.default.removeItem(at: media.appending(path: name))
    }

    func remove() {
      try? FileManager.default.removeItem(at: root.appending(path: Self.record))
      try? FileManager.default.removeItem(at: root)
    }

    /// Every file that is there, with its length.
    func contents() -> [(name: String, bytes: UInt64)] {
      let files = try? FileManager.default.contentsOfDirectory(
        at: media, includingPropertiesForKeys: [.fileSizeKey])
      return (files ?? []).map { ($0.lastPathComponent, $0.length) }
    }

    /// Bytes that are free, or that the system would make room for. Nil if it does not say.
    func free() -> UInt64? {
      // The address keeps the first answer, and the viewer makes room in the meantime.
      var root = root
      root.removeAllCachedResourceValues()
      let values = try? root.resourceValues(forKeys: [
        .volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey,
      ])
      // On a disk that is not the one of the system, the first is zero.
      let sizes = [
        values?.volumeAvailableCapacityForImportantUsage,
        values?.volumeAvailableCapacity.map(Int64.init),
      ]
      return sizes.compactMap { $0 }.max().map(UInt64.init(clamping:))
    }

    private func write(_ data: Data, to file: URL) throws {
      let new = root.appending(path: Self.temporary)
      try data.write(to: new)
      try rename(new, to: file)
    }

    private func rename(_ new: URL, to file: URL) throws {
      // Otherwise a device that loses its power could keep the name and lose the bytes.
      let handle = try FileHandle(forWritingTo: new)
      _ = fcntl(handle.fileDescriptor, F_BARRIERFSYNC)
      try handle.close()
      guard
        Darwin.rename(new.path(percentEncoded: false), file.path(percentEncoded: false)) == 0
      else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
    }
  }

  extension URL {
    /// The size of a file.
    var length: UInt64 {
      UInt64(clamping: (try? resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0)
    }
  }
#endif
