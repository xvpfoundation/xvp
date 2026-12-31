import AppKit
import XVP

extension Session {
  func perform(_ action: KeyAction) {
    switch action {
    case .togglePlayback: togglePlayback()
    case .skip(let forward): skip(forward: forward)
    case .nudge(let forward): skip(forward: forward, by: 5)
    case .step(let forward): step(forward: forward)
    case .toStart: seek(toShare: 0)
    case .toEnd: seek(toShare: 1)
    case .toTenth(let tenth): seek(toShare: Double(tenth) / 10)
    case .volume(let up): changeVolume(by: up ? 0.05 : -0.05)
    case .fullVolume: setVolume(1)
    case .noVolume: setVolume(0)
    case .toggleMute: toggleMute()
    case .faster: changeSpeed(faster: true)
    case .slower: changeSpeed(faster: false)
    case .normalSpeed: setSpeed(1)
    case .toggleSubtitles: toggleSubtitles()
    case .toggleFullScreen: window?.toggleFullScreen()
    case .leave:
      if panel != nil {
        panel = nil
      } else if isFullScreen {
        window?.toggleFullScreen()
      }
    case .chapter(let forward): goToChapter(forward: forward)
    case .markLoop: markLoop()
    case .nextItem: playNext()
    case .previousItem: playPrevious()
    }
  }
}
