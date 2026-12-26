import AVFoundation
import Synchronization

/// Marks a picture, and hears when the system takes it to the screen.
///
/// Everybody in the process hears of the marks of everybody else, and the system puts bare
/// pointers into its own, for example while it makes a thumbnail. Swift must not look into
/// those, so this only compares which mark it is. An observer of `NotificationCenter` looks.
final class PictureMark {
  /// An empty one that does not change would be the same object each time.
  private let mark = NSMutableDictionary()

  private static let reports = Mutex<[ObjectIdentifier: @Sendable () -> Void]>([:])
  private static let listens: Void = CFNotificationCenterAddObserver(
    CFNotificationCenterGetLocalCenter(), nil,
    { _, _, _, _, mark in
      guard let mark else { return }
      // It comes twice, from the decoder and from the output.
      PictureMark.reports.withLock { $0.removeValue(forKey: ObjectIdentifier(mark)) }?()
    },
    kCMSampleBufferConsumerNotification_BufferConsumed, nil, .deliverImmediately)

  /// Nothing is reported once this is gone.
  init(_ picture: CMSampleBuffer, report: @escaping @Sendable () -> Void) {
    Self.listens
    Self.reports.withLock { $0[ObjectIdentifier(mark)] = report }
    CMSetAttachment(
      picture, key: kCMSampleBufferAttachmentKey_PostNotificationWhenConsumed, value: mark,
      attachmentMode: kCMAttachmentMode_ShouldPropagate)
  }

  deinit {
    _ = Self.reports.withLock { $0.removeValue(forKey: ObjectIdentifier(mark)) }
  }
}
