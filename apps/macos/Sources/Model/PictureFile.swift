import CoreGraphics
import CoreTransferable
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The picture on the screen for the share menu. It is written once somebody takes it.
struct SharedPicture: Transferable {
  let write: @Sendable () async throws -> URL

  static var transferRepresentation: some TransferRepresentation {
    FileRepresentation(exportedContentType: .png) { SentTransferredFile(try await $0.write()) }
  }
}

/// Writes a picture of a film to the disk.
nonisolated enum PictureFile {
  /// Never replaces a file. A second one with the same name gets a number.
  @concurrent static func write(_ image: CGImage, name: String, to folder: URL) async throws -> URL
  {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let data = NSMutableData()
    guard
      let output = CGImageDestinationCreateWithData(
        data, UTType.png.identifier as CFString, 1, nil)
    else { throw CocoaError(.fileWriteUnknown) }
    CGImageDestinationAddImage(output, image, nil)
    guard CGImageDestinationFinalize(output) else { throw CocoaError(.fileWriteUnknown) }
    // A full disk leaves half a file, which must not have the name of a picture.
    let draft = folder.appending(path: ".\(UUID().uuidString).png")
    defer { try? FileManager.default.removeItem(at: draft) }
    try (data as Data).write(to: draft)
    // These two have a meaning in a path.
    let name = name.replacing("/", with: "-").replacing(":", with: ".")
    var number = 1
    while true {
      let file = folder.appending(path: number == 1 ? "\(name).png" : "\(name) \(number).png")
      do {
        try FileManager.default.moveItem(at: draft, to: file)
        return file
      } catch CocoaError.fileWriteFileExists {
        number += 1
      }
    }
  }
}
