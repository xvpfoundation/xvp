import AppKit
import Observation
import XVP

/// Small pictures of films that were played, from the place where they stopped.
@Observable final class Posters {
  static let shared = Posters(folder: .cachesDirectory.appending(path: "XVP/Posters"))

  private var images: [URL: NSImage] = [:]
  @ObservationIgnored private var asked: Set<URL> = []
  @ObservationIgnored private let folder: URL

  init(folder: URL) { self.folder = folder }

  /// The picture of an entry, once there is one.
  func image(for entry: History.Entry) -> NSImage? { images[entry.url] }

  /// Read the picture from the disk, or make it.
  func load(_ entry: History.Entry) async {
    // Without a length, the film has just begun, and a picture from later says more.
    guard entry.url.isFileURL, entry.duration > 0, asked.insert(entry.url).inserted else {
      return
    }
    let file = folder.appending(path: entry.url.fingerprint + ".jpg")
    let time = entry.position > 0 ? entry.position : entry.duration * 0.2
    if let image = await Self.find(file, of: entry.url, at: time) {
      // Somebody cleared the list while this one was made.
      guard asked.contains(entry.url) else {
        try? FileManager.default.removeItem(at: file)
        return
      }
      images[entry.url] = image
    } else if Task.isCancelled {
      // The row left the screen. It asks again when it comes back.
      asked.remove(entry.url)
    }
  }

  /// The place changed, so another picture says better where the film stopped.
  func forget(_ url: URL) {
    asked.remove(url)
    images[url] = nil
    try? FileManager.default.removeItem(at: folder.appending(path: url.fingerprint + ".jpg"))
  }

  /// Also the pictures of films that are not in the list any more.
  func forgetAll() {
    images = [:]
    asked = []
    try? FileManager.default.removeItem(at: folder)
  }

  @concurrent private static func find(_ file: URL, of film: URL, at time: Double) async -> NSImage?
  {
    if let data = try? Data(contentsOf: file) { return NSImage(data: data) }
    guard FileManager.default.fileExists(atPath: film.path) else { return nil }
    if MediaFiles.isAudio(film) {
      let art = try? await XVPMedia.inspect(film).artwork?.data
      return art.flatMap { NSImage(data: $0) }
    }
    guard let image = try? await XVPMedia.thumbnail(film, at: time, maximumSize: 480) else {
      return nil
    }
    let bitmap = NSBitmapImageRep(cgImage: image)
    if let data = bitmap.representation(using: .jpeg, properties: [.compressionFactor: 0.8]) {
      let folder = file.deletingLastPathComponent()
      try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
      try? data.write(to: file, options: .atomic)
    }
    return NSImage(cgImage: image, size: .zero)
  }
}

/// A chapter keeps its picture between visits to the panel. Only its row needs to redraw.
@Observable final class ChapterPicture {
  let frame: PreviewFrame
  private(set) var image: CGImage?

  init(_ frame: PreviewFrame) { self.frame = frame }

  func load() async {
    guard image == nil, let picture = await frame.image() else { return }
    image = picture
  }
}

/// Short-lived pictures for chapters and the pointer. Nothing goes to disk.
struct PreviewFrame: Equatable {
  let url: URL
  let time: Double

  func image() async -> CGImage? {
    guard !Task.isCancelled, url.isFileURL else { return nil }
    let image = try? await XVPMedia.thumbnail(url, at: time, maximumSize: 160)
    return Task.isCancelled ? nil : image
  }
}
