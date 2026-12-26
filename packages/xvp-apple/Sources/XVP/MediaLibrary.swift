import Foundation
import XVPBridge

/// What files are and which of them belong together, as far as their names say.
///
/// This opens no file and lists no folder. The rules come from the engine, so they are the
/// same on every platform.
public enum MediaLibrary {
  /// What a file is, as far as its name says.
  public enum Kind: Sendable, Hashable {
    /// A film, or another file with pictures.
    case video
    /// A song, or another file with only sound.
    case audio
    /// Subtitles in a file of their own.
    case subtitles
    /// A list of other files: `.m3u` or `.pls`.
    case playlist
  }

  /// Nil if the name says none of these. Such a file can still play, as a stream in an `.m3u8`
  /// or `.mpd` file does. A folder can have the name of a film too.
  public static func kind(of url: URL) -> Kind? {
    switch withText(url.lastPathComponent, xvp_apple_v1_file_kind) {
    case 1: .video
    case 2: .audio
    case 3: .subtitles
    case 4: .playlist
    default: nil
    }
  }

  /// In the order in which people expect names, with 2 before 10.
  public static func sorted(_ files: [URL]) -> [URL] {
    pick(files, .order(names: files.map(name)))
  }

  /// The films next to a film or the songs next to a song, in their order. The file itself is
  /// among them if the list has it.
  public static func neighbors(of file: URL, in files: [URL]) -> [URL] {
    pick(files, .neighbors(file: name(file), names: files.map(name)))
  }

  /// The subtitles that belong to a film, such as `Film.srt`, `Film.en.srt` and
  /// `Film - English.srt`.
  ///
  /// - Parameters:
  ///   - files: What is in the folder of the film, with the other films.
  ///   - below: What is in folders for subtitles next to it. A file there can have only a
  ///     language as its name, if the folder of the film has no other film.
  public static func subtitles(
    for film: URL, in files: [URL], below: [URL] = []
  ) -> [URL] {
    let names = Question.subtitles(
      film: name(film), names: files.map(name), below: below.map(name))
    return pick(files + below, names)
  }

  /// Whether a folder next to a film is one that people keep its subtitles in, such as `Subs`.
  public static func holdsSubtitles(_ folder: URL) -> Bool {
    withText(folder.lastPathComponent, xvp_apple_v1_holds_subtitles) == 1
  }

  /// The language in the name of a file of subtitles, such as `en` in `Film.en.srt`.
  public static func language(ofSubtitles file: URL, for film: URL) -> String? {
    let question = Question.language(film: name(film), file: name(file))
    return (ask(question) as [String?]?)?.first ?? nil
  }

  /// Whether a file goes on where another one ends, as the episodes of a series do. Two films
  /// that only share a folder do not.
  public static func follows(_ next: URL, after file: URL) -> Bool {
    withText(name(file)) { file, size in
      withText(name(next)) { xvp_apple_v1_file_follows(file, size, $0, $1) }
    } == 1
  }

  /// A disk can have the same letter in two forms, and the engine compares only one of them.
  private static func name(_ file: URL) -> String {
    file.lastPathComponent.precomposedStringWithCanonicalMapping
  }

  private enum Question: Encodable {
    case order(names: [String])
    case neighbors(file: String, names: [String])
    case subtitles(film: String, names: [String], below: [String])
    case language(film: String, file: String)
  }

  private static func ask<Answer: Decodable>(_ question: Question) -> Answer? {
    guard let bytes = try? JSONEncoder().encode(question) else { return nil }
    return bytes.withUnsafeBytes { raw in
      let data = raw.bindMemory(to: UInt8.self).baseAddress
      return try? decodePayload(Answer.self, xvp_apple_v1_library(data, UInt(raw.count)))
    }
  }

  private static func pick(_ files: [URL], _ question: Question) -> [URL] {
    let places: [Int] = ask(question) ?? []
    return places.filter(files.indices.contains).map { files[$0] }
  }
}

/// Rules for positions that come from people or from another day.
public enum PlaybackPosition {
  /// Read `90`, `1:30` or `1:02:03`, as somebody types it. Nil for anything else.
  public static func parse(_ text: String) -> TimeInterval? {
    let seconds = withText(text, xvp_apple_v1_typed_position)
    return seconds >= 0 ? seconds : nil
  }

  /// Whether a viewer wants to go on here another day. Nobody looks for their place in a song
  /// or in a short clip, right after the start, or in the closing credits. Sound of ten
  /// minutes or more is a podcast or a book.
  public static func isWorthResuming(
    _ position: TimeInterval, of duration: TimeInterval, isSound: Bool = false
  ) -> Bool {
    xvp_apple_v1_worth_resuming(duration, position, isSound ? 1 : 0) == 1
  }
}

extension MediaTrack {
  /// The codec under the name that people know, such as `HEVC` or `Dolby Digital Plus`.
  /// Empty if the source does not say.
  public var codecName: String {
    guard let name = withText(codec, xvp_apple_v1_codec_name) else { return "" }
    defer { xvp_apple_v1_free_link(name) }
    return String(cString: name)
  }
}

/// Lend the UTF-8 of a text to the engine.
private func withText<Result>(
  _ text: String, _ body: (UnsafePointer<UInt8>?, UInt) -> Result
) -> Result {
  var text = text
  return text.withUTF8 { body($0.baseAddress, UInt($0.count)) }
}
