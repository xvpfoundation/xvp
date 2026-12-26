package com.xvpfoundation.xvp

/**
 * Makes what an app sees out of what Rust says. A [SimulatedEngine] has one of its own, because a test wants to see the
 * very tracks and subtitles that it has given.
 */
internal open class Interpreter {

    open fun tracks(news: News.Offer): Offered = news.tracks()

    /** What the file or the stream says. An app can say more in its [Media]. */
    open fun metadata(news: News.About?, sessionData: List<SessionData> = emptyList()): Metadata {
        val tags = news?.tags.orEmpty()
        return Metadata(
            title = tags["title"],
            artist = tags["artist"] ?: tags["album_artist"],
            album = tags["album"],
            tags = tags,
            sessionData = sessionData,
        )
    }

    open fun chapters(news: News.About): List<Chapter> = news.chapters.map { Chapter(it.title, it.start, it.end) }

    /** @param before the last ones of the same item. Those of its pictures that are still there do not come again */
    open fun cues(news: News.Cues, before: List<Cue> = emptyList()): List<Cue> = news.cues.map { it.toCue(before) }

    open fun ad(spot: News.Ad.Spot): Ad =
        Ad(spot.id, spot.index, spot.count, duration = spot.duration, canSkip = spot.canSkip)
}

private fun EngineCue.toCue(before: List<Cue>): Cue =
    Cue(
        text = text,
        start = start,
        end = end,
        styles = styles.map { it.toStyle() },
        placement = place?.toPlacement(),
        appImage = null,
        isSecond = isSecond,
        picture =
            picture?.let { picture ->
                picture.toPicture() ?: before.firstNotNullOfOrNull { it.picture?.takeIf { it.number == picture.number } }
            },
    )

private fun EngineCue.Style.toStyle(): CueStyle =
    CueStyle(
        start = start,
        end = end,
        isBold = flags and 1 != 0,
        isItalic = flags and 2 != 0,
        isUnderlined = flags and 4 != 0,
        isStruckThrough = flags and 8 != 0,
    )

private fun EngineCue.Place.toPlacement(): CuePlacement =
    CuePlacement(
        x = x.toFloat(),
        y = y.toFloat(),
        anchorX = anchorX.toFloat(),
        anchorY = anchorY.toFloat(),
        line = line,
        size = size?.toFloat(),
        alignment = align.toFloat(),
        direction =
            when (direction) {
                EngineCue.Direction.Horizontal -> CueDirection.Horizontal
                EngineCue.Direction.Left -> CueDirection.VerticalLeft
                EngineCue.Direction.Right -> CueDirection.VerticalRight
            },
    )
