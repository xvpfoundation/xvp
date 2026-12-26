import Foundation
import Testing

@testable import XVP

struct MediaLibraryTests {
  private func files(_ names: String...) -> [URL] { names.map { URL(filePath: "/films/\($0)") } }

  @Test func aNameSaysWhatAFileIs() {
    let kinds = files("Film.MKV", "Song.flac", "Film.en.srt", "List.m3u", "Notes.txt", "Folder")
      .map(MediaLibrary.kind)
    #expect(kinds == [.video, .audio, .subtitles, .playlist, nil, nil])
  }

  @Test func filesThatBelongTogetherAreFound() {
    let all = files("Élan 10.mkv", "song.mp3", "Élan 2.mkv", "Élan 2.en.srt", "Élan 2 - French.ass")
    #expect(MediaLibrary.neighbors(of: all[2], in: all) == [all[2], all[0]])
    #expect(MediaLibrary.subtitles(for: all[2], in: all) == [all[4], all[3]])
    #expect(MediaLibrary.language(ofSubtitles: all[4], for: all[2]) == "fr")
    #expect(MediaLibrary.language(ofSubtitles: all[0], for: all[2]) == nil)
    #expect(MediaLibrary.sorted(all).map(\.lastPathComponent).last == "song.mp3")
    #expect(MediaLibrary.sorted([]).isEmpty)
    #expect(MediaLibrary.holdsSubtitles(URL(filePath: "/films/Subs")))
  }

  @Test func aFolderForSubtitlesBelongsToTheOnlyFilm() {
    let near = files("Film.mkv", "Film.srt")
    let below = files("Subs/2_English.srt", "Subs/notes.txt")
    #expect(MediaLibrary.subtitles(for: near[0], in: near, below: below) == [near[1], below[0]])
    #expect(MediaLibrary.language(ofSubtitles: below[0], for: near[0]) == "en")
  }

  /// A download has other bytes for the same letter than a file that a Mac wrote.
  @Test(arguments: ["Мой фильм", "أفلام", "ガンダム", "한국 영화"])
  func theFormOfALetterMakesNoDifference(title: String) {
    let film = files(title.precomposedStringWithCanonicalMapping + ".mkv")[0]
    let text = files(title.decomposedStringWithCanonicalMapping + ".en.srt")[0]
    #expect(MediaLibrary.subtitles(for: film, in: [film, text]) == [text])
    #expect(MediaLibrary.language(ofSubtitles: text, for: film) == "en")
  }

  @Test func onlyALaterEpisodeFollows() {
    let all = files("Show S01E09.mkv", "Show S01E10.mkv", "Beach 1.mov", "Beach 2.mov")
    #expect(MediaLibrary.follows(all[1], after: all[0]))
    #expect(!MediaLibrary.follows(all[0], after: all[1]))
    #expect(!MediaLibrary.follows(all[3], after: all[2]))
  }

  @Test func positionsAreReadAndKept() {
    #expect(PlaybackPosition.parse("1:02:03") == 3723)
    #expect(PlaybackPosition.parse("0") == 0)
    #expect(PlaybackPosition.parse("soon") == nil)
    #expect(PlaybackPosition.parse("") == nil)
    #expect(PlaybackPosition.isWorthResuming(600, of: 5400))
    #expect(!PlaybackPosition.isWorthResuming(5395, of: 5400))
    #expect(PlaybackPosition.isWorthResuming(60, of: 240))
    #expect(!PlaybackPosition.isWorthResuming(60, of: 240, isSound: true))
  }

  @Test func aCodecHasTheNameThatPeopleKnow() {
    var track = MediaTrack(id: .init(kind: .video, index: 0))
    #expect(track.codecName.isEmpty)
    track.codec = #"video/mp4; codecs="hvc1.2.4.L153""#
    #expect(track.codecName == "HEVC")
  }
}
