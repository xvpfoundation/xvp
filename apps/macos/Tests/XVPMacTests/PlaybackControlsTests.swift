import Foundation
import Testing

@testable import MacUI

struct PlaybackControlsTests {
  @Test func timelinePreviewStaysBetweenTheTitleAndTheControlsOrBelowThem() throws {
    for height: CGFloat in [192, 216, 259, 340, 1080] {
      for title: CGFloat in [0, 32] {
        for y in stride(from: title + 12, through: height - 99, by: 1) {
          let controls = CGRect(x: 12, y: y, width: 316, height: 87)
          let room = TimelinePreview.room(around: controls, height: height, titleBar: title)
          try #require(room.height >= 28)
          #expect(room.height <= (room.below ? height - controls.maxY : controls.minY - title))
        }
      }
    }
  }

  @Test(arguments: [12, 59, 60, 3599, 3600, 7199])
  func eachTenthHasDistinctVisualAndSpokenFeedback(_ second: Int) {
    let times = (0...10).map { Double(second * 10 + $0) / 10 }
    #expect(Set(times.map { Timecode.precise($0) }).count == times.count)
    #expect(Set(times.map { Timecode.spoken($0, tenths: true) }).count == times.count)
  }

  @Test func jumpingAcrossAReorderedMovieFindsEveryFrame() async throws {
    let film = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../samples/night-signal.mp4").standardizedFileURL
    let index = try await FrameIndex(film)
    let frames = try #require(index)
    try #require(frames.count == 1440)
    // Visit every frame out of order, including both sides of each index boundary.
    for i in 0..<frames.count {
      let number = i * 131 % frames.count
      let time = (Double(number) / 24 * 1_000_000).rounded(.down) / 1_000_000
      #expect(await frames.number(at: time) == number)
    }
  }

  @Test func framesFollowThePictureRatherThanAnAverageRate() async throws {
    let clips = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata").standardizedFileURL
    for (name, count) in [("Clip.mp4", 96), ("Camera.mov", 50), ("Variable.mp4", 8)] {
      let loaded = try await FrameIndex(clips.appending(path: name))
      let frames = try #require(loaded)
      #expect(frames.count == count)
      #expect(await frames.number(at: 0) == 0)
      #expect(await frames.number(at: 999) == count - 1)
      if name == "Variable.mp4" {
        for (frame, time) in [(0, 0.039), (1, 0.04), (1, 0.15), (2, 0.16), (3, 0.24), (4, 0.40)] {
          #expect(await frames.number(at: time) == frame)
        }
      } else {
        for n in (0..<count).reversed() {
          let rate = name == "Clip.mp4" ? 24.0 : 25.0
          #expect(await frames.number(at: Double(n) / rate) == n)
        }
      }
    }
    let remote = try #require(URL(string: "https://example.org/film.mp4"))
    let unsupported = try await FrameIndex(remote)
    #expect(unsupported == nil)
  }

  @Test func networkHistoryIsBoundedAndLeavesGaps() {
    var history = NetworkHistory()
    for i in 0..<10000 {
      history.add(speed: Double(i), bitrate: i, buffered: Double(i % 40))
    }
    #expect(history.samples.count == 60)
    #expect(history.samples.first?.speed == 9940)
    history.add(speed: .infinity, bitrate: nil, buffered: -2)
    #expect(history.samples.last?.speed == nil)
    #expect(history.samples.last?.bitrate == nil)
    #expect(history.samples.last?.buffered == nil)
  }

  @Test func aVerticalDragKeepsItsTime() {
    var drag = TimelineDrag()
    #expect(drag.move(to: CGPoint(x: 50, y: 9), width: 100) == 50)
    #expect(drag.move(to: CGPoint(x: 50, y: 129), width: 100) == 50)
    let fine = drag.move(to: CGPoint(x: 70, y: 129), width: 100)
    #expect(fine > 50 && fine < 60)
    #expect(drag.move(to: CGPoint(x: 70, y: 9), width: 100) == fine)
    #expect(drag.move(to: CGPoint(x: 80, y: 9), width: 100) == fine + 10)
  }

  @Test func aDragPastEitherEndComesBackWithThePointer() {
    var drag = TimelineDrag()
    #expect(drag.move(to: CGPoint(x: 50, y: 9), width: 100) == 50)
    #expect(drag.move(to: CGPoint(x: 160, y: 9), width: 100) == 100)
    #expect(drag.move(to: CGPoint(x: 80, y: 9), width: 100) == 80)
    #expect(drag.move(to: CGPoint(x: -40, y: 9), width: 100) == 0)
    #expect(drag.move(to: CGPoint(x: 20, y: 9), width: 100) == 20)
  }

  @Test func aLoopCannotCrossItselfOrLeaveTheFilm() {
    let range = 0.0...60
    let loop = 10.0...15
    #expect(LoopEnd.start.moving(loop, to: 21, in: range) == (15.0 - 0.1).nextDown...15)
    #expect(LoopEnd.end.moving(loop, to: 1, in: range) == 10...10.1.nextUp)
    #expect(LoopEnd.start.moving(loop, to: -2, in: range) == 0...15)
    #expect(LoopEnd.end.moving(loop, to: 90, in: range) == 10...60)
  }

  @Test func repeatedAdjustmentsStayInsideTheTimeline() {
    var loop = 1.0...2
    var drag = TimelineDrag()
    for i in 0..<10000 {
      let x = drag.move(to: CGPoint(x: (i * 13) % 491, y: (i * 71) % 321), width: 300)
      let end: LoopEnd = i.isMultiple(of: 2) ? .start : .end
      loop = end.moving(loop, to: x / 5, in: 0...60)
      #expect(loop.upperBound - loop.lowerBound >= 0.1)
      #expect(loop.lowerBound >= 0 && loop.upperBound <= 60)
    }
  }

  @Test func buttonHelpFollowsCustomKeys() {
    var keys = KeyBindings()
    #expect(keys.help("Mute", .mute) == "Mute (M)")
    keys.assign("u", to: .mute)
    #expect(keys.help("Mute", .mute) == "Mute (U)")
    keys.assign("⌥⇧n", to: .nextChapter)
    let commands = ShortcutsView.playbackKeys(keys)
    let entries = (commands.navigation + commands.playback).flatMap(\.keys)
    for action in KeyBindings.Command.allCases {
      #expect(entries.contains(keys[action].uppercased()))
    }
  }

  @Test func compactControlsKeepActiveToolsWithinReach() {
    #expect(PlaybackTool.compact(captions: true, speed: 1.25) == [.captions, .speed])
    #expect(PlaybackTool.compact(captions: false, speed: 1) == [.captions, .pip])
    #expect(PlaybackTool.compact(captions: false, speed: 0.75) == [.speed, .pip])
  }

  @Test func endOfFilmHasNoNegativeZero() {
    #expect(Timecode.remaining(0, duration: 4) == "0:00")
    #expect(Timecode.remaining(21, duration: 60) == "−0:21")
    #expect(Timecode.remaining(0, duration: 3900) == "0:00:00")
  }

  @Test func controlsFitTheirContent() {
    #expect(TransportLayout.requiredWidth(102, 122, 118) == 374)
    #expect(TransportLayout.requiredWidth(118, 122, 102) == 374)
    #expect(TransportLayout.requiredWidth(28, 114, 28) == 186)
  }

  @Test func controlsAreRemembered() throws {
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    settings.tools = [.captions]
    #expect(Preferences(store: store).tools == [.captions])
  }

  @Test func keyboardPreventsHiddenControls() {
    let chrome = Chrome()
    chrome.hold(.keyboard, true)
    chrome.hide()
    #expect(chrome.isVisible)
    chrome.hold(.keyboard, false)
    chrome.hide()
    #expect(!chrome.isVisible)
  }
}
