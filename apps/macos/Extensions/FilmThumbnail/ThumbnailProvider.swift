import FinderMedia
import QuickLookThumbnailing

final class ThumbnailProvider: QLThumbnailProvider {
  // Quick Look explicitly allows an asynchronous reply. Each request hands its callback
  // to a single task, which calls it once and never shares it with another task.
  private struct Reply: @unchecked Sendable {
    let finish: (QLThumbnailReply?, Error?) -> Void
  }

  override func provideThumbnail(
    for request: QLFileThumbnailRequest, _ handler: @escaping (QLThumbnailReply?, Error?) -> Void
  ) {
    let size = request.maximumSize
    let extent = max(size.width, size.height) * request.scale
    guard extent.isFinite, extent > 0 else {
      return handler(nil, CocoaError(.fileReadUnknown))
    }
    let url = request.fileURL
    let reply = Reply(finish: handler)
    // When the host supplies a current progress, moving on cancels the decoder too.
    let progress = Progress(totalUnitCount: 1)
    let task = Task {
      defer {
        progress.cancellationHandler = nil
        progress.completedUnitCount = 1
      }
      do {
        if progress.isCancelled { throw CancellationError() }
        let image = try await FinderMovie.thumbnail(
          url, pixels: Int(min(4096, extent.rounded(.up))))
        try Task.checkCancellation()
        let target = FinderMovie.fit(image, in: size)
        reply.finish(
          QLThumbnailReply(contextSize: target) { context in
            context.draw(image, in: CGRect(origin: .zero, size: target))
            return true
          }, nil)
      } catch {
        reply.finish(nil, error)
      }
    }
    progress.cancellationHandler = { task.cancel() }
  }
}
