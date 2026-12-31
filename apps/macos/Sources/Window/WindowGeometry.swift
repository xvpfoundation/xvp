import CoreGraphics

/// How large a window is, and where. All of it is plain arithmetic, so that it can be tested.
nonisolated enum WindowGeometry {
  /// The controls need this much.
  static let least = CGSize(width: 340, height: 192)
  /// The side panel has room next to the controls from this width on.
  static let widthWithPanel: CGFloat = 616
  /// In a narrower window it stands on the controls, and needs this height.
  static let heightWithPanel: CGFloat = 340

  /// The smallest window for a picture of this shape, or for music if there is none.
  static func minimum(for picture: CGSize?, hasPanel: Bool = false) -> CGSize {
    guard let picture, picture.width > 0, picture.height > 0 else {
      return CGSize(width: least.width, height: hasPanel ? heightWithPanel : 220)
    }
    var scale = max(least.width / picture.width, least.height / picture.height)
    if hasPanel {
      let room = min(widthWithPanel / picture.width, heightWithPanel / picture.height)
      scale = max(scale, room)
    }
    return CGSize(
      width: (picture.width * scale).rounded(), height: (picture.height * scale).rounded())
  }

  /// On a short or narrow display the picture may need bars to leave room for the controls.
  static func windowShape(for picture: CGSize, hasPanel: Bool = false, in screen: CGSize) -> CGSize
  {
    let size = minimum(for: picture, hasPanel: hasPanel)
    if size.width > screen.width {
      let height = hasPanel && screen.width < widthWithPanel ? heightWithPanel : least.height
      return CGSize(width: screen.width, height: height)
    }
    if size.height > screen.height {
      let width = hasPanel && screen.height < heightWithPanel ? widthWithPanel : least.width
      return CGSize(width: width, height: screen.height)
    }
    return picture
  }

  /// The largest size in the shape of the picture that fits.
  static func fit(_ picture: CGSize, in limit: CGSize) -> CGSize {
    guard picture.width > 0, picture.height > 0 else { return limit }
    let scale = min(limit.width / picture.width, limit.height / picture.height)
    return CGSize(
      width: (picture.width * scale).rounded(.down), height: (picture.height * scale).rounded(.down)
    )
  }

  static func largestWindow(for picture: CGSize, hasPanel: Bool, in limit: CGSize) -> CGSize {
    let shape = windowShape(for: picture, hasPanel: hasPanel, in: limit)
    let most = fit(shape, in: limit)
    let least = minimum(for: shape, hasPanel: hasPanel)
    return CGSize(width: max(most.width, least.width), height: max(most.height, least.height))
  }

  /// A new window: one point for each pixel of the picture, and never more than most of the
  /// screen, so that it still looks like a window.
  static func opening(_ picture: CGSize, screen: CGRect) -> CGRect {
    let limit = CGSize(width: screen.width * 0.86, height: screen.height * 0.86)
    let isSmall = picture.width <= limit.width && picture.height <= limit.height
    let size = clamp(isSmall ? picture : fit(picture, in: limit), picture: picture, screen: screen)
    return center(size, on: CGPoint(x: screen.midX, y: screen.midY), in: screen)
  }

  /// The same window for a picture of another shape. It keeps its middle and its area, so a
  /// playlist of different films does not shrink step by step. If it may grow, a film after a
  /// tiny clip gets the size that it would have alone.
  static func reshape(
    _ frame: CGRect, to picture: CGSize, growing: Bool = false, screen: CGRect
  ) -> CGRect {
    guard picture.width > 0, picture.height > 0 else { return frame }
    let middle = CGPoint(x: frame.midX, y: frame.midY)
    if growing {
      let alone = opening(picture, screen: screen).size
      if alone.width * alone.height > frame.width * frame.height {
        return center(alone, on: middle, in: screen)
      }
    }
    let ratio = picture.width / picture.height
    let width = (frame.width * frame.height * ratio).squareRoot()
    let size = clamp(
      CGSize(width: width.rounded(), height: (width / ratio).rounded()), picture: picture,
      screen: screen)
    return center(size, on: CGPoint(x: frame.midX, y: frame.midY), in: screen)
  }

  /// The same window with another width.
  static func resize(_ frame: CGRect, width: CGFloat, picture: CGSize, screen: CGRect) -> CGRect {
    guard picture.width > 0, picture.height > 0 else { return frame }
    let size = clamp(
      CGSize(width: width.rounded(), height: (width * picture.height / picture.width).rounded()),
      picture: picture, screen: screen)
    return center(size, on: CGPoint(x: frame.midX, y: frame.midY), in: screen)
  }

  private static func clamp(_ size: CGSize, picture: CGSize, screen: CGRect) -> CGSize {
    let shape = windowShape(for: picture, in: screen.size)
    if shape != picture { return shape }
    let least = minimum(for: picture)
    if size.width < least.width || size.height < least.height { return least }
    if size.width <= screen.width && size.height <= screen.height { return size }
    return largestWindow(for: picture, hasPanel: false, in: screen.size)
  }

  /// Around a point, and moved as far as needed to be on the screen.
  static func center(_ size: CGSize, on point: CGPoint, in screen: CGRect) -> CGRect {
    let size = CGSize(width: min(size.width, screen.width), height: min(size.height, screen.height))
    var origin = CGPoint(x: point.x - size.width / 2, y: point.y - size.height / 2)
    origin.x = max(screen.minX, min(origin.x, screen.maxX - size.width))
    origin.y = max(screen.minY, min(origin.y, screen.maxY - size.height))
    return CGRect(origin: CGPoint(x: origin.x.rounded(), y: origin.y.rounded()), size: size)
  }
}
