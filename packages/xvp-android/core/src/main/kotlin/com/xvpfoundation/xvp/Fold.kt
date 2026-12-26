package com.xvpfoundation.xvp

/** What the viewer wants. */
internal data class Wish(
    /** Whether there is something to play. */
    val isOpen: Boolean = false,
    val plays: Boolean = false,
    /** Why it stands still if it does not play. */
    val reason: PauseReason = PauseReason.Requested,
    /**
     * The last command that moves playback. Pausing is none: it would make the news of the end look old, and hide the end
     * for a moment.
     */
    val move: Int = 0,
)

/** What the engine has said last about the open item. That was a moment ago. */
internal data class Report(
    val status: PlaybackStatus = PlaybackStatus.Loading,
    /** The last command that moves playback and that the engine had heard by then. */
    val move: Int = 0,
    /** Whether the first picture or sound has been there. */
    val isReady: Boolean = false,
) {
    /** Whether nothing comes any more, unless somebody goes elsewhere. */
    val isOver: Boolean
        get() = status == PlaybackStatus.Ended || status is PlaybackStatus.Failed

    /** Whether the engine waits for media. */
    val isWaiting: Boolean
        get() = status == PlaybackStatus.Buffering || status is PlaybackStatus.Reconnecting

    /** Playback goes elsewhere. Who waits goes on waiting until the engine has an answer, so that no spinner blinks. */
    fun moved(number: Int): Report = if (isWaiting) copy(move = number) else this

    /**
     * The next report. It says "playing" also where the engine waits for a wish, because the viewer knows that better. News
     * from before the last [moved] say nothing.
     */
    fun after(news: News.Status, error: () -> XvpException): Report {
        if (news.number < move) return this
        val status =
            when (news.phase) {
                News.Status.Phase.Loading,
                News.Status.Phase.Buffering -> if (isReady) PlaybackStatus.Buffering else PlaybackStatus.Loading
                News.Status.Phase.Paused,
                News.Status.Phase.Playing -> PlaybackStatus.Playing
                News.Status.Phase.Reconnecting -> PlaybackStatus.Reconnecting(maxOf(news.attempt, 1))
                News.Status.Phase.Ended -> PlaybackStatus.Ended
                News.Status.Phase.Failed -> PlaybackStatus.Failed(error())
            }
        return copy(status = status, move = news.number)
    }
}

/** What the viewer sees: what they want, unless something [hold]s it or the engine knows better. */
internal fun fold(wish: Wish, hold: PauseReason?, report: Report): PlaybackStatus {
    // Otherwise the engine talks about a place that the viewer has left already.
    val isCurrent = report.move >= wish.move
    return when {
        !wish.isOpen -> PlaybackStatus.Idle
        isCurrent && report.isOver -> report.status
        !wish.plays -> PlaybackStatus.Paused(wish.reason)
        hold != null -> PlaybackStatus.Interrupted(hold)
        !report.isReady -> PlaybackStatus.Loading
        isCurrent && report.isWaiting -> report.status
        else -> PlaybackStatus.Playing
    }
}
