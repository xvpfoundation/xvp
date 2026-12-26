package com.xvpfoundation.xvp

import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Asks the engine for small pictures. There is one question at a time: a new one takes the place of the one before, which
 * gets no picture.
 *
 * @param lock that of the [PlayerCore]. Whoever calls [ask], [forget], [rest] or [close] has it
 */
@OptIn(InternalXvpApi::class)
internal class Thumbnails(private val engine: PlayerEngine, private val scope: CoroutineScope, private val lock: Any) {

    class Question(val number: Int, val item: Int) {
        val answer = CompletableDeferred<News.Preview.Picture?>()
    }

    private var asked: Question? = null
    private var numbers = 0
    private var rest: Job? = null

    /** Whoever asks says with [rest] that it does not wait any more, with or without an answer. */
    fun ask(item: Int, position: Duration): Question {
        forget()
        val question = Question(++numbers, item)
        asked = question
        engine.send(Command.Preview(question.number, position, SIZE))
        rest?.cancel()
        return question
    }

    /**
     * The decoder stays for a while, because a finger on a timeline wants the next picture soon. That time begins only
     * here: on a busy device the picture itself can take longer.
     */
    fun rest(question: Question) {
        if (numbers != question.number) return
        rest =
            scope.launch {
                delay(PATIENCE)
                synchronized(lock) { if (numbers == question.number) engine.send(Command.Preview(++numbers, null)) }
            }
    }

    fun hear(news: News.Preview) {
        val question =
            synchronized(lock) {
                val question = asked?.takeIf { it.number == news.number } ?: return
                asked = null
                question
            }
        question.answer.complete(news.picture.takeIf { news.item == question.item })
    }

    /** No answer will come any more. Whoever waits goes on, but not inside of the lock. */
    fun forget() {
        val question = asked ?: return
        asked = null
        scope.launch { question.answer.complete(null) }
    }

    fun close() {
        forget()
        rest?.cancel()
        numbers++ // whoever still waits calls rest, and then there is no engine any more
    }

    private companion object {
        /** Pixels of the longer side. */
        const val SIZE = 512

        val PATIENCE = 3.seconds
    }
}
