import FinderMedia
import Quartz
import SwiftUI
import XVP

final class PreviewController: NSViewController, QLPreviewingController {
  private let movie = FinderMovie()

  override func loadView() {
    view = NSHostingView(rootView: PlayerView(movie.player))
  }

  func preparePreviewOfFile(at url: URL) async throws {
    try await movie.open(url)
    if let size = movie.player.pictureSize {
      let scale = min(960 / size.width, 720 / size.height)
      preferredContentSize = CGSize(width: size.width * scale, height: size.height * scale)
    }
  }

  override func viewDidDisappear() {
    movie.close()
    super.viewDidDisappear()
  }
}
