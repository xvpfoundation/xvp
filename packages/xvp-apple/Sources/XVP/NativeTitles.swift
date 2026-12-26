import AVFoundation

/// One optional AVFoundation output per native item. The delegate queue
/// and all of the player's connection and seek state are on the main actor.
@MainActor
final class NativeTitles: NSObject, @preconcurrency AVPlayerItemMetadataOutputPushDelegate {
  private weak var player: XVPPlayer?
  private weak var item: AVPlayerItem?
  // Filter after delivery. An identifier filter on the output returned
  // raw event times instead of item times for a fragmented HLS edit.
  private let output = AVPlayerItemMetadataOutput(identifiers: nil)
  private var pending: Task<Void, Never>?

  init(player: XVPPlayer, item: AVPlayerItem) {
    self.player = player
    self.item = item
    super.init()
    output.setDelegate(self, queue: .main)
    item.add(output)
  }

  func stop() {
    pending?.cancel()
    pending = nil
    output.setDelegate(nil, queue: nil)
    item?.remove(output)
    item = nil
    player = nil
  }

  func metadataOutput(
    _ output: AVPlayerItemMetadataOutput,
    didOutputTimedMetadataGroups groups: [AVTimedMetadataGroup],
    from track: AVPlayerItemTrack?
  ) {
    guard let player, let item, player.output.currentItem === item,
      output === self.output, groups.count <= 64
    else { return }
    let operation = player.snapshotOperation
    for group in groups.reversed() {
      let start = group.timeRange.start.seconds
      let end = group.timeRange.end.seconds
      guard start.isFinite, end.isFinite, start >= 0, end > start,
        group.items.count <= 64,
        let title = group.items.last(where: { $0.identifier == .id3MetadataTitleDescription })
      else { continue }
      let interval = start..<end
      pending?.cancel()
      pending = Task { [weak self] in
        guard let value = try? await title.load(.stringValue),
          !Task.isCancelled, !value.isEmpty, value.utf8.count <= 4096,
          let player = self?.player, let item = self?.item,
          player.output.currentItem === item, player.snapshotOperation == operation,
          interval.contains(item.currentTime().seconds)
        else { return }
        player.onNativeTitle?(value, interval)
      }
      break
    }
  }
}
