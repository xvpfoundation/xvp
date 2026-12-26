import Foundation
import Testing
import XVP

@MainActor @Suite(.serialized) struct LibraryTests {
  @Test(arguments: [false, true])
  func resumeRemoteEdition(reader: Bool) async throws {
    let origin = try #require(ProcessInfo.processInfo.environment["XVP_LIBRARY"])
    let route = reader ? "reader" : "native"
    let host = try #require(URL(string: origin + "/" + route))
    var options = XVPOptions()
    if reader {
      options.mode = .finite
      options.hardware = false
    }
    let folder = try #require(ProcessInfo.processInfo.environment["XVP_LIBRARY_DATA"])
    let dir = URL(filePath: folder).appending(path: route)
    let saved = dir.appending(path: "queue")
    let resume = dir.appending(path: "bookmarks")
    let reference = dir.appending(path: "expected-order")
    let slot = 1023
    if ProcessInfo.processInfo.environment["XVP_LIBRARY_PHASE"] == "relaunch" {
      let ids = try JSONDecoder().decode([UUID].self, from: Data(contentsOf: reference))
      try #require(ids.count == 4096 && Set(ids).count == 4096)
      var library = Dictionary(
        uniqueKeysWithValues: ids.map { id in
          (
            id,
            XVPQueue.Item(
              host.appending(path: "relaunch.mp4"), title: id.uuidString, options: options)
          )
        })
      let (queue, index) = try XVPQueue.restore(Data(contentsOf: saved), library: library)
      defer { queue.removeAll() }
      try #require(index == slot && queue.items.map(\.title) == ids.map(\.uuidString))
      try #require(queue.repeatMode == .all && queue.player.state == .idle)
      let player = queue.player
      player.isMuted = true
      try await queue.play(at: slot)
      player.pause()
      try #require(player.usesSoftwareDecoding == reader)
      let bookmarks = try XVPBookmarks(
        mediaID: ids[slot], duration: try #require(player.duration),
        restoring: Data(contentsOf: resume))
      try #require(bookmarks.entries.count == 64 && bookmarks.resumePosition == 3.25)
      try #require(bookmarks.entries[30].label == "عربي 30")
      try await player.seek(to: bookmarks.resumePosition)
      let image = try #require(await player.snapshot())
      let observed = try stamp(image)
      try #require(observed == 78 && player.state == .paused)
      try await player.shutdown()
      print("XVP LIBRARY relaunched \(route) frame=\(observed)")
      if !reader {
        // The same cut without audio must exercise automatic MP4 fallback.
        library[ids[slot]] = XVPQueue.Item(host.appending(path: "silent.mp4"))
        let (silent, selected) = try XVPQueue.restore(Data(contentsOf: saved), library: library)
        defer { silent.removeAll() }
        try #require(selected == slot)
        silent.player.isMuted = true
        let events = silent.player.events()
        try await silent.play(at: slot)
        silent.player.pause()
        try #require(silent.player.usesSoftwareDecoding && silent.player.reconnectAttempts == 0)
        try await silent.player.seek(to: bookmarks.resumePosition)
        let picture = try #require(await silent.player.snapshot())
        let marker = try stamp(picture)
        try #require(marker == 78 && silent.index == slot)
        try await silent.player.shutdown()
        var fallbacks = 0
        for await event in events {
          if event.kind == .fallback { fallbacks += 1 }
          if case .finished = event.kind { break }
        }
        try #require(fallbacks == 1)
        print("XVP LIBRARY fallback frame=\(marker)")
      }
      return
    }
    let ids = (0..<4096).map { _ in UUID() }
    let items = ids.map { _ in
      XVPQueue.Item(host.appending(path: "initial.mp4"), title: "XVP-private", options: options)
    }
    let mapping = Dictionary(uniqueKeysWithValues: zip(items.map(\.id), ids))
    let queue = XVPQueue(items)
    queue.player.isMuted = true
    queue.repeatMode = .all
    defer { queue.removeAll() }
    try await queue.play(at: slot)
    queue.player.pause()
    let edition = ids[slot]
    let duration = try #require(queue.player.duration)
    try #require(abs(duration - 5) < 0.001 && queue.player.usesSoftwareDecoding == reader)
    let markers = try XVPSkipMarkers(
      [
        .init(.intro, start: 0, end: 1.25), .init(.credits, start: 3, end: 4.5),
      ], duration: duration)
    let intro = try #require(markers.active(at: queue.player.currentTime))
    try #require(intro.kind == .intro)
    try await queue.player.seek(to: intro.end)
    let openingImage = try #require(await queue.player.snapshot())
    let opening = try stamp(openingImage)
    try #require(opening == 30)
    var marks = try XVPBookmarks(mediaID: edition, duration: duration)
    for i in 0..<64 { try marks.save(at: Double(i) / 24, label: "عربي \(i)") }
    let entry = try #require(marks.entries.first { $0.position == intro.end })
    #expect(throws: XVPError.seekUnavailable) { try marks.save(at: 4.8, label: "full") }
    try await queue.player.seek(to: 3.25)
    let session = try #require(queue.player.playbackReport())
    for _ in 0..<16 {
      let previous = queue.items.map(\.id)
      queue.shuffle()
      let current = queue.items.map(\.id)
      try #require(previous.prefix(slot + 1) == current.prefix(slot + 1))
      try #require(Set(current) == Set(previous) && current != previous)
      try #require(
        queue.index == slot && queue.player.playbackReport() == session
          && queue.player.state == .paused && abs(queue.player.currentTime - 3.25) < 0.001)
    }
    let order = try queue.archive(libraryIDs: mapping)
    let positions = try marks.archive(resumingAt: queue.player.currentTime)
    let text = String(decoding: order, as: UTF8.self)
    #expect(!text.contains("XVP-private") && !text.contains("http") && !text.contains("mp4"))
    let keys = try queue.items.map { try #require(mapping[$0.id]) }
    try await queue.player.shutdown()
    queue.removeAll()
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
    try JSONEncoder().encode(keys).write(to: reference, options: .atomic)
    try order.write(to: saved, options: .atomic)
    try positions.write(to: resume, options: .atomic)
    let replacement = host.appending(path: "replacement.mp4")
    var library = Dictionary(
      uniqueKeysWithValues: ids.map { id in
        (id, XVPQueue.Item(replacement, title: id.uuidString, options: options))
      })
    let removed = library.removeValue(forKey: edition)
    let selected = try #require(removed)
    #expect(throws: XVPError.invalidSource) { try XVPQueue.restore(order, library: library) }
    library[edition] = selected
    for divisor in [2, 3, 7, 31] {
      let partial = dir.appending(path: "interrupted")
      try order.dropLast(order.count / divisor).write(to: partial)
      let missingTail = try Data(contentsOf: partial)
      #expect(throws: XVPError.invalidSource) {
        try XVPQueue.restore(missingTail, library: library)
      }
      try positions.dropLast(positions.count / divisor).write(to: partial)
      let missingMarks = try Data(contentsOf: partial)
      #expect(throws: XVPError.seekUnavailable) {
        try XVPBookmarks(mediaID: edition, duration: duration, restoring: missingMarks)
      }
    }
    #expect(throws: XVPError.seekUnavailable) {
      try XVPBookmarks(mediaID: UUID(), duration: duration, restoring: positions)
    }
    let (fresh, index) = try XVPQueue.restore(Data(contentsOf: saved), library: library)
    defer { fresh.removeAll() }
    try #require(
      fresh.player.state == .idle && fresh.index == nil && index == slot && fresh.repeatMode == .all
    )
    try #require(fresh.items.map(\.title) == keys.map(\.uuidString))
    fresh.player.isMuted = true
    try await fresh.play(at: slot)
    fresh.player.pause()
    let active = fresh.player
    try #require(active.usesSoftwareDecoding == reader)
    let restored = try XVPBookmarks(
      mediaID: edition, duration: try #require(active.duration), restoring: Data(contentsOf: resume)
    )
    try #require(restored.entries == marks.entries)
    try await active.seek(to: restored.resumePosition)
    let credits = try #require(markers.active(at: active.currentTime))
    try #require(credits.kind == .credits)
    for (time, expected) in [
      (restored.resumePosition, 78), (credits.end, 108), (entry.position, 30),
    ] {
      try await active.seek(to: time)
      let actualImage = try #require(await active.snapshot())
      let actual = try stamp(actualImage)
      print("XVP LIBRARY \(route) expected=\(expected) actual=\(actual)")
      try #require(actual == expected && active.state == .paused)
    }
    for (time, expected) in [(1.249999, 29), (1.25, 30), (1.250001, 30), (1.27, 30)] {
      try await active.seek(to: time)
      let image = try #require(await active.snapshot())
      let observed = try stamp(image)
      print(
        "XVP LIBRARY boundary \(route) t=\(time) landed=\(active.currentTime) stamp=\(observed)")
      try #require(observed == expected)
    }
    let cancelled = Task { try await active.seek(to: 2) }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    try #require(abs(active.currentTime - 1.27) < 0.000001 && active.state == .paused)
    let stale = Task { try await active.seek(to: 2) }
    await Task.yield()
    try await active.open(replacement, decoding: reader ? .software : .native)
    do { try await stale.value } catch is CancellationError {}
    try await active.seek(to: 0.5)
    let lastImage = try #require(await active.snapshot())
    let last = try stamp(lastImage)
    try #require(last == 12 && active.state == .paused)
    try await active.shutdown()
    #expect(await active.snapshot() == nil)
    print("XVP LIBRARY finished \(route)")
  }
}
