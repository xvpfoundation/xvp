package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals

class FoldTest {

    private val wish = Wish(isOpen = true, plays = true, move = 5)
    private val report = Report(PlaybackStatus.Playing, move = 5, isReady = true)
    private val failed = PlaybackStatus.Failed(XvpException.Network())
    private val held = PauseReason.OtherApp

    @Test
    fun nothingIsOpenAtFirst() {
        for (status in statuses) assertEquals(PlaybackStatus.Idle, fold(Wish(), held, Report(status, move = 9)))
    }

    @Test
    fun whoWantsNothingGetsAPause() {
        val wish = wish.copy(plays = false)
        for (status in statuses - PlaybackStatus.Ended - failed) {
            assertEquals(PlaybackStatus.Paused(), fold(wish, null, report.copy(status = status)))
            assertEquals(PlaybackStatus.Paused(), fold(wish, held, report.copy(status = status)))
            assertEquals(PlaybackStatus.Paused(), fold(wish, null, report.copy(status = status, isReady = false)))
        }
    }

    @Test
    fun aPauseSaysWhy() {
        val wish = wish.copy(plays = false, reason = PauseReason.Disconnected)
        assertEquals(PlaybackStatus.Paused(PauseReason.Disconnected), fold(wish, null, report))
    }

    @Test
    fun itLoadsUntilSomethingIsThere() {
        for (status in statuses - PlaybackStatus.Ended - failed) {
            val report = Report(status, move = 5)
            assertEquals(PlaybackStatus.Loading, fold(wish, null, report))
            assertEquals(PlaybackStatus.Loading, fold(wish, null, report.copy(move = 4)))
        }
    }

    @Test
    fun whatWaitsSaysSo() {
        val lost = PlaybackStatus.Reconnecting(3)
        assertEquals(PlaybackStatus.Playing, fold(wish, null, report))
        assertEquals(PlaybackStatus.Buffering, fold(wish, null, report.copy(status = PlaybackStatus.Buffering)))
        assertEquals(lost, fold(wish, null, report.copy(status = lost)))
    }

    @Test
    fun aHoldCountsMoreThanAnyWaiting() {
        val interrupted = PlaybackStatus.Interrupted(held)
        for (status in statuses - PlaybackStatus.Ended - failed) {
            assertEquals(interrupted, fold(wish, held, report.copy(status = status)))
            assertEquals(interrupted, fold(wish, held, report.copy(status = status, isReady = false)))
        }
    }

    @Test
    fun theEndCountsMoreThanAWishOrAHold() {
        for (status in listOf(PlaybackStatus.Ended, failed)) {
            for (plays in listOf(true, false)) {
                for (hold in listOf(null, held)) {
                    val wish = wish.copy(plays = plays)
                    assertEquals(status, fold(wish, hold, report.copy(status = status)))
                    assertEquals(status, fold(wish, hold, report.copy(status = status, isReady = false)))
                }
            }
        }
    }

    @Test
    fun aPlaceThatTheViewerHasLeftSaysNothing() {
        for (status in statuses) {
            assertEquals(PlaybackStatus.Playing, fold(wish, null, report.copy(status = status, move = 4)))
            assertEquals(
                PlaybackStatus.Paused(),
                fold(wish.copy(plays = false), null, report.copy(status = status, move = 4)),
            )
        }
    }

    /** Otherwise the spinner of somebody who drags the slider in a tunnel would blink with each step. */
    @Test
    fun whoWaitsGoesOnWaitingUntilThereIsAnAnswer() {
        val wish = wish.copy(move = 6)
        for (status in listOf(PlaybackStatus.Buffering, PlaybackStatus.Reconnecting(2))) {
            val moved = report.copy(status = status).moved(6)
            assertEquals(status, fold(wish, null, moved))
            // This was on its way already.
            assertEquals(status, fold(wish, null, moved.after(news(News.Status.Phase.Playing, number = 5))))
            val answer = moved.after(news(News.Status.Phase.Playing, number = 6))
            assertEquals(PlaybackStatus.Playing, fold(wish, null, answer))
        }
        for (status in listOf(PlaybackStatus.Playing, PlaybackStatus.Ended)) {
            assertEquals(PlaybackStatus.Playing, fold(wish, null, report.copy(status = status).moved(6)))
        }
    }

    @Test
    fun whatTheEngineDoesBecomesAStatus() {
        fun statusOf(phase: News.Status.Phase, isReady: Boolean = true) =
            Report(isReady = isReady).after(news(phase, number = 5)).status
        assertEquals(PlaybackStatus.Playing, statusOf(News.Status.Phase.Playing))
        // The viewer knows better whether they want to play.
        assertEquals(PlaybackStatus.Playing, statusOf(News.Status.Phase.Paused))
        assertEquals(PlaybackStatus.Buffering, statusOf(News.Status.Phase.Buffering))
        assertEquals(PlaybackStatus.Buffering, statusOf(News.Status.Phase.Loading))
        assertEquals(PlaybackStatus.Loading, statusOf(News.Status.Phase.Buffering, isReady = false))
        assertEquals(PlaybackStatus.Reconnecting(1), statusOf(News.Status.Phase.Reconnecting))
        assertEquals(PlaybackStatus.Ended, statusOf(News.Status.Phase.Ended))
        assertEquals(failed, statusOf(News.Status.Phase.Failed))
        val report = Report().after(news(News.Status.Phase.Playing, number = 5))
        assertEquals(5, report.move)
        assertEquals(false, report.isReady)
    }

    private fun news(phase: News.Status.Phase, number: Int) = News.Status(1, number, phase, attempt = 0)

    private fun Report.after(news: News.Status) = after(news) { failed.error }

    @Test
    fun newsOfALaterCommandCount() {
        assertEquals(PlaybackStatus.Ended, fold(wish, null, report.copy(status = PlaybackStatus.Ended, move = 6)))
    }

    private val statuses =
        listOf(
            PlaybackStatus.Loading,
            PlaybackStatus.Playing,
            PlaybackStatus.Buffering,
            PlaybackStatus.Reconnecting(2),
            PlaybackStatus.Ended,
            failed,
        )
}
