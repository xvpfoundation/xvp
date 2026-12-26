// What `Player` shares with `XVPPlayer`, under names that fit its other types.

/// One line of subtitles, with its time.
public typealias SubtitleCue = XVPCue

/// A named part of a source.
public typealias Chapter = XVPChapter

/// Bytes that the application has or can get.
public typealias ByteSource = XVPByteSource

/// Changes to sound and picture, for ``PlaybackOptions/processing``.
public typealias ProcessingOptions = XVPOptions
