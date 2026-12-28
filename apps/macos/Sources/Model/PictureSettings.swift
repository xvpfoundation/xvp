import SwiftUI
import XVP

/// How the viewer wants to see the picture of this film.
nonisolated struct PictureSettings: Equatable {
  /// A shape for films that say the wrong one.
  enum Shape: String, CaseIterable, Identifiable {
    case original
    case standard = "4:3"
    case wide = "16:9"
    case tall = "9:16"
    case desktop = "16:10"
    case cinema = "1.85:1"
    case scope = "2.39:1"

    var id: Self { self }
    var title: String { self == .original ? String(localized: .macOriginal) : rawValue }
    var ratio: CGFloat? {
      switch self {
      case .original: nil
      case .standard: 4 / 3
      case .wide: 16 / 9
      case .tall: 9 / 16
      case .desktop: 16 / 10
      case .cinema: 1.85
      case .scope: 2.39
      }
    }
  }

  var shape = Shape.original
  /// Quarter turns to the right, from 0 to 3.
  var turns = 0
  var isMirrored = false
  /// Fill the window, and cut off what is too much.
  var fills = false
  private(set) var zoom = 1.0
  /// Where a larger picture is, from -1 to 1 to the right and down.
  private var panX = 0.0
  private var panY = 0.0
  var colors = VideoColors.original

  static let zooms = 1.0...4.0

  mutating func turn(_ clockwise: Bool) { turns = (turns + (clockwise ? 1 : 3)) % 4 }

  var transform: XVPVideoTransform? {
    guard turns != 0 || isMirrored || zoom != 1 else { return nil }
    return XVPVideoTransform(
      clockwiseQuarterTurns: turns, mirrored: isMirrored, zoom: zoom, panX: panX, panY: panY)
  }

  /// Make the picture larger around a point, and move it. `place` is where the whole picture is.
  mutating func zoom(
    to zoom: Double, around point: UnitPoint = .center, movedBy way: CGSize = .zero,
    place: CGRect
  ) {
    guard
      let new = XVPVideoTransform(zoom: self.zoom, panX: panX, panY: panY)?
        .zoomed(to: zoom, around: point, movedBy: way, picture: place.size)
    else { return }
    (self.zoom, panX, panY) = (new.zoom, new.panX, new.panY)
  }

  /// Where a picture of this size is in an area, as shares of the area. It can be larger.
  func place(of picture: CGSize, in area: CGSize) -> CGRect {
    let size = size(of: picture)
    guard size.width > 0, size.height > 0, area.width > 0, area.height > 0 else {
      return CGRect(x: 0, y: 0, width: 1, height: 1)
    }
    let across = area.width / size.width
    let along = area.height / size.height
    let scale = fills ? max(across, along) : min(across, along)
    let share = CGSize(width: scale / across, height: scale / along)
    return CGRect(
      x: (1 - share.width) / 2, y: (1 - share.height) / 2, width: share.width,
      height: share.height)
  }

  /// The size on the screen of a picture of this size, which is also the shape of the window.
  func size(of picture: CGSize) -> CGSize {
    var size = picture
    if let ratio = shape.ratio, picture.height > 0 {
      // Like a television, keep the lines and change their length.
      size.width = (picture.height * ratio).rounded()
    }
    return turns.isMultiple(of: 2) ? size : CGSize(width: size.height, height: size.width)
  }
}
