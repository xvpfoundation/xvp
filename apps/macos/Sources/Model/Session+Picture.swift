import AppKit
import SwiftUI
import XVP

extension Session {
  /// Text selection needs a stationary frame that matches the picture in the window.
  var still: Still? {
    guard preferences.readsText, player.status == .paused || player.status == .ended,
      !scrubbing.isActive,
      player.pictureSize != nil, picture.transform == nil, !player.pictureInPicture.isActive
    else { return nil }
    return Still(item: queue.currentItem?.id, time: player.clock.time)
  }

  func turn(clockwise: Bool) { picture.turn(clockwise) }

  /// The picture bounds as fractions of the window size.
  private var picturePlace: CGRect {
    picture.place(of: player.pictureSize ?? .zero, in: window?.size ?? .zero)
  }

  /// The zoom at which the black bars are gone.
  var fillingZoom: Double {
    let place = picturePlace
    return 1 / max(min(place.width, place.height), 0.01)
  }

  func zoom(
    to zoom: Double, around point: UnitPoint = .center, movedBy way: CGSize = .zero,
    quietly: Bool = false
  ) {
    picture.zoom(to: zoom, around: point, movedBy: way, place: picturePlace)
    guard !quietly else { return }
    let size = picture.zoom.formatted(.percent.precision(.fractionLength(0)))
    notices.show(
      "plus.magnifyingglass",
      picture.zoom == 1 ? String(localized: .macWholePicture) : String(localized: .macZoom(size)))
  }

  /// Pan a zoomed picture by a distance in points.
  func movePicture(by way: CGSize) {
    guard let size = window?.size, size.width > 0, size.height > 0 else { return }
    zoom(
      to: picture.zoom,
      movedBy: CGSize(width: way.width / size.width, height: way.height / size.height),
      quietly: true)
  }

  func toggleFilling() {
    picture.fills.toggle()
    notices.show(
      picture.fills ? "arrow.up.left.and.arrow.down.right" : "arrow.down.right.and.arrow.up.left",
      picture.fills ? String(localized: .macFillsTheWindow) : String(localized: .macWholePicture))
  }

  /// Save the picture on the screen as a file.
  func savePicture() async {
    guard let image = await copyOfPicture() else { return }
    do {
      let file = try await PictureFile.write(
        image, name: pictureName, to: preferences.pictureFolder)
      notices.show("camera", String(localized: .macSaved(file.lastPathComponent)), for: .seconds(2))
    } catch {
      problem = Problem(
        title: String(localized: .macCannotSaveThePicture),
        reason: (error as? PlaybackError)?.macDescription ?? error.localizedDescription)
    }
  }

  private var pictureName: String {
    "\(title) \(Timecode.text(player.currentTime).replacing(":", with: "."))"
  }

  /// Write the picture on the screen for another app. The system removes the file later.
  func pictureToShare() async throws -> URL {
    guard let image = await copyOfPicture() else { throw CocoaError(.fileReadNoPermission) }
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    return try await PictureFile.write(image, name: pictureName, to: folder)
  }

  /// What is on the screen. A protected film gives no picture away.
  private func copyOfPicture() async -> CGImage? {
    let image = await player.snapshot()
    if image == nil {
      notices.show("camera", String(localized: .macThisPictureCannotBeCopied), for: .seconds(2))
    }
    return image
  }

  /// The selected words, or the picture if there are none.
  func copy() async {
    guard !selectedWords.isEmpty else { return await copyPicture() }
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(selectedWords, forType: .string)
  }

  func copyPicture() async {
    guard let image = await copyOfPicture() else { return }
    let size = NSSize(width: image.width, height: image.height)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.writeObjects([NSImage(cgImage: image, size: size)])
    notices.show("doc.on.clipboard", String(localized: .macPictureCopied), for: .seconds(1.5))
  }
}
