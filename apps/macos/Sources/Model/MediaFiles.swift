import Foundation
import XVP

/// Finds the files that belong together on a disk. ``MediaLibrary`` knows the rules.
nonisolated enum MediaFiles {
  static func isList(_ url: URL) -> Bool {
    MediaLibrary.kind(of: url) == .playlist && !isFolder(url)
  }

  static func isAudio(_ url: URL) -> Bool { MediaLibrary.kind(of: url) == .audio }

  static func isSubtitles(_ url: URL) -> Bool {
    MediaLibrary.kind(of: url) == .subtitles && !isFolder(url)
  }

  // A disk or a server can take its time, so the application calls these.

  /// Everything to play in these files, folders and lists.
  @concurrent static func media(in urls: [URL]) async -> [(url: URL, title: String?)] {
    var found: [(url: URL, title: String?)] = []
    for url in urls {
      if isList(url) {
        guard let items = try? await XVPQueue.playlist(url) else {
          // A stream can have the name of a list, and the player says why it cannot open one.
          // Between good files, it would only stop the music.
          if urls.count == 1 || !url.isFileURL { found.append((url, nil)) }
          continue
        }
        found += items.map { ($0.url, $0.title) }
      } else if isFolder(url) {
        found += media(below: url).map { ($0, nil) }
      } else if !isSubtitles(url) {
        found.append((url, nil))
      }
    }
    return found
  }

  /// The films or the songs next to a file, and where the file itself is among them. Nil for a
  /// hidden file, which is not in the list.
  @concurrent static func around(_ file: URL) async -> (files: [URL], index: Int)? {
    let files = MediaLibrary.neighbors(
      of: file, in: contents(of: file.deletingLastPathComponent()))
    return files.firstIndex { isSame($0, file) }.map { (files, $0) }
  }

  /// Subtitles that somebody keeps next to a film, in the same folder or in one with a name
  /// such as `Subs`.
  @concurrent static func sidecars(of film: URL) async -> [URL] {
    let near = contents(of: film.deletingLastPathComponent())
    let below = near.filter { MediaLibrary.holdsSubtitles($0) && isFolder($0) }
    return MediaLibrary.subtitles(for: film, in: near, below: below.flatMap(contents(of:)))
  }

  /// Whether this is a single film or song, and nothing that contains some.
  @concurrent static func isSingle(_ urls: [URL]) async -> Bool {
    urls.count == 1 && !isList(urls[0]) && !isFolder(urls[0])
  }

  @concurrent static func size(of file: URL) async -> Int? {
    try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize
  }

  /// What finds the file again after somebody moved it.
  @concurrent static func bookmark(of file: URL) async -> Data? {
    try? file.bookmarkData(options: .minimalBookmark)
  }

  /// Read a file of subtitles. A film that somebody took for one does not fill the memory.
  @concurrent static func read(_ file: URL) async throws -> Data {
    let size = try file.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
    guard size <= 32 << 20 else { throw CocoaError(.fileReadTooLarge) }
    return try Data(contentsOf: file)
  }

  private static func isSame(_ one: URL, _ other: URL) -> Bool {
    // Most disks of a Mac do not care about capitals. The name comes first, because a folder
    // can have thousands of files.
    guard one.lastPathComponent.caseInsensitiveCompare(other.lastPathComponent) == .orderedSame
    else { return false }
    if one.standardizedFileURL.path == other.standardizedFileURL.path { return true }
    guard let first = try? one.resourceValues(forKeys: [.fileResourceIdentifierKey]),
      let second = try? other.resourceValues(forKeys: [.fileResourceIdentifierKey]),
      let identifier = first.fileResourceIdentifier
    else { return false }
    return identifier.isEqual(second.fileResourceIdentifier)
  }

  static func isFolder(_ url: URL) -> Bool {
    guard url.isFileURL else { return false }
    let values = try? url.resourceValues(forKeys: [.isDirectoryKey, .isPackageKey])
    return values?.isDirectory == true && values?.isPackage != true
  }

  /// The films and songs of a folder and of the folders in it, one folder after the other.
  private static func media(below folder: URL) -> [URL] {
    let files = MediaLibrary.sorted(contents(of: folder))
    let media = files.filter {
      [.video, .audio].contains(MediaLibrary.kind(of: $0)) && !isFolder($0)
    }
    return media + files.filter { isFolder($0) && !isLink($0) }.flatMap(media(below:))
  }

  /// A link to a folder can lead back to where it is.
  private static func isLink(_ url: URL) -> Bool {
    (try? url.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == true
  }

  private static func contents(of folder: URL) -> [URL] {
    let files = try? FileManager.default.contentsOfDirectory(
      at: folder, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)
    return files ?? []
  }
}
