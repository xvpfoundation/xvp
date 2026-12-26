package com.xvpfoundation.xvp

import kotlin.math.abs
import kotlin.random.Random
import kotlin.random.nextInt
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.test.fail
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest

/**
 * Thousands of short stories: commands, calls, tunnels, ends and failures in random order, with an engine that hears late
 * and answers late. A [Viewer] knows what somebody expects to see.
 *
 * A story that fails names its number. Tell that one alone to find out why.
 */
@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
class StoriesTest {

    @Test
    fun thePlayerShowsWhatTheViewerExpects() = runTest(timeout = 5.minutes) { repeat(STORIES) { tell(it) } }

    // Stories that the test itself once got wrong.

    @Test fun fromTheEndToTheEndIsNoFlicker() = runTest { tell(21354) }

    @Test fun whoeverWaitsAtTheEndGoesOnOnlyOnce() = runTest { tell(119733) }

    /** The coroutine that waits for the spinner begins late in it. */
    @Test fun aSpinnerIsNotLate() = runTest { tell(379070) }

    private fun TestScope.tell(number: Int) {
        val story = Story(this, number)
        try {
            story.tell()
        } catch (error: Throwable) {
            throw AssertionError("Story $number: ${error.message}\n${story.steps.joinToString("\n")}", error)
        }
    }

    private companion object {
        const val STORIES = 20_000
    }
}

/**
 * What there is to see, by rules as simple as they can be. It knows nothing of numbers, of what is prepared or of what is
 * on its way.
 */
@OptIn(InternalXvpApi::class)
private class Viewer(private val remembers: Boolean, private val lengths: (String) -> Duration) {
    /** Where the viewer has stopped in the items that they have left. */
    private val places = HashMap<String, Duration>()

    /** Where the current item is, if there was a picture of it. */
    var here: Duration? = null

    var items = emptyList<String>()
        private set

    var index = -1
        private set

    var repeat = Repeat.Off
    var skips = false
    var plays = false
        private set

    private var reason = PauseReason.Requested
    var hold: PauseReason? = null

    /** [PlaybackStatus.Ended], a failure, or null. */
    var end: PlaybackStatus? = null
        private set

    /** Whether the item has followed the one before by itself, so that nobody expects to wait. */
    var isSequel = false
        private set

    /** Where playback is, as long as it stands still or nobody could have seen it move. */
    var goal: Duration? = null

    /** Counts whatever moves playback. */
    var moves = 0
        private set

    /** All items that the viewer has gone to. */
    val seen = ArrayList<String>()

    /** Whether the current item has yet to open. At the end of the queue it can stay so. */
    private var isUnopened = false
    private var isBroken = false
    private var failures = 0

    val current: String?
        get() = items.getOrNull(index)

    private val next: Int?
        get() = if (index + 1 < items.size) index + 1 else 0.takeIf { items.isNotEmpty() && repeat == Repeat.All }

    val following: Int?
        get() = if (repeat == Repeat.One) index.takeIf { it >= 0 } else next

    // What the viewer does

    fun open(items: List<String>, index: Int, plays: Boolean) {
        if (items.isEmpty()) return stop()
        failures = 0
        val isSame = current == items[index]
        if (!isSame) leave()
        this.items = items
        this.index = index
        when {
            !isSame -> begin()
            end is PlaybackStatus.Failed -> end = null
            end == PlaybackStatus.Ended && plays -> goTo(index)
            else -> leaveEnd()
        }
        if (plays) want()
    }

    /** The order is another one, but the item goes on. If it is there twice, only the player knows at which [place]. */
    fun mix(order: List<String>, place: Int) {
        assertEquals(items.sorted(), order.sorted())
        assertEquals(current, order.getOrNull(place))
        items = order
        index = place
    }

    fun stop() {
        leave()
        items = emptyList()
        index = -1
        pause()
        move(null)
    }

    /** Remembers the place. */
    fun leave() {
        val id = current ?: return
        if (remembers && end != PlaybackStatus.Ended) here?.let { keep(id, it) }
    }

    private fun keep(id: String, place: Duration) {
        val kept = placeToKeep(place, Duration.ZERO..lengths(id), isSound = false)
        if (kept == null) places -= id else places[id] = kept
    }

    /** @param last what was there before. The same item twice in a row is a new start */
    private fun begin(last: String? = null) {
        isUnopened = true
        isSequel = false
        move(places[current].takeIf { current != last } ?: Duration.ZERO)
    }

    private fun move(goal: Duration?) {
        if (isUnopened) current?.let(seen::add)
        isUnopened = false
        isBroken = false
        moves++
        end = null
        this.goal = goal
    }

    fun play() {
        failures = 0
        want()
        if (end == PlaybackStatus.Ended) goTo(following ?: 0)
        end = null
    }

    private fun want() {
        plays = true
        reason = PauseReason.Requested
    }

    fun pause() {
        plays = false
        reason = PauseReason.Requested
    }

    fun seekTo(position: Duration?) {
        if (index >= 0) move(position)
    }

    /** @param isShown whether there is a picture to start from */
    fun step(isForward: Boolean, isShown: Boolean) {
        pause()
        if (!isShown || isBroken || end is PlaybackStatus.Failed || isForward && end == PlaybackStatus.Ended) return
        seekTo(null)
    }

    fun next() {
        failures = 0
        next?.let(::goTo)
    }

    fun skipTo(index: Int) {
        failures = 0
        if (items.isNotEmpty()) goTo(index.coerceIn(items.indices))
    }

    fun previous(isAtStart: Boolean) {
        failures = 0
        val before = if (index > 0) index - 1 else items.lastIndex.takeIf { it >= 0 && repeat == Repeat.All }
        if (isAtStart && before != null) goTo(before) else seekTo(Duration.ZERO)
    }

    private fun goTo(index: Int) {
        // The current one starts over.
        if (index == this.index) return move(Duration.ZERO)
        leave()
        val last = current
        this.index = index
        begin(last)
    }

    /** The item goes on at the nearest place that it has in [new]. If it is gone, what came after it is next. */
    fun edit(new: List<String>) {
        if (new.isEmpty()) return stop()
        val here = nearest(new, current)
        if (here != null) {
            items = new
            index = here
            return leaveEnd()
        }
        leave()
        val later = items.drop(index + 1).firstOrNull { it in new }
        val earlier = items.take(maxOf(index, 0)).lastOrNull { it in new }
        val place = nearest(new, later) ?: earlier?.let { new.lastIndexOf(it) + 1 } ?: 0
        val isEnd = place == new.size && repeat != Repeat.All
        items = new
        index = if (isEnd) new.lastIndex else place % new.size
        if (!isEnd) return begin()
        isUnopened = false
        move(Duration.ZERO)
        end = PlaybackStatus.Ended
        isUnopened = true
    }

    private fun nearest(items: List<String>, id: String?): Int? =
        items.indices.filter { items[it] == id }.minByOrNull { abs(it - index) }

    /** What the viewer waits for at the end is here. */
    private fun leaveEnd() {
        if (end == PlaybackStatus.Ended && plays && index + 1 < items.size) goTo(index + 1)
    }

    /** The item has another address. With that it may work. */
    fun change(id: String) {
        if (id == current && end is PlaybackStatus.Failed) end = null
    }

    // What happens by itself

    fun isReady() {
        failures = 0
    }

    /** @param goesOn whether the engine plays the next item already. Then it makes no difference who pauses now */
    fun ended(goesOn: Boolean = false) {
        end = PlaybackStatus.Ended
        places -= checkNotNull(current)
        val next = following
        if (!plays && !goesOn || next == null) return
        val isOther = next != index
        goTo(next)
        isSequel = isOther
    }

    fun failed(error: XvpException) {
        // What is over cannot fail any more, but no picture comes from there either.
        if (end == PlaybackStatus.Ended) {
            isBroken = true
            return
        }
        leave()
        end = PlaybackStatus.Failed(error)
        failures++
        val next = next
        val skips = skips && plays && error !is XvpException.Network && repeat != Repeat.One
        if (skips && next != null && failures < items.size) goTo(next)
    }

    fun stopped(reason: PauseReason) {
        plays = false
        this.reason = reason
    }

    /** @param phase what the engine does */
    fun status(phase: News.Status.Phase?): PlaybackStatus =
        when {
            index < 0 -> PlaybackStatus.Idle
            end == PlaybackStatus.Ended && !plays && following != null -> PlaybackStatus.Paused(reason)
            end != null -> checkNotNull(end)
            !plays -> PlaybackStatus.Paused(reason)
            hold != null -> PlaybackStatus.Interrupted(checkNotNull(hold))
            else ->
                when (phase) {
                    null,
                    News.Status.Phase.Loading -> PlaybackStatus.Loading
                    News.Status.Phase.Playing -> PlaybackStatus.Playing
                    News.Status.Phase.Buffering -> PlaybackStatus.Buffering
                    News.Status.Phase.Reconnecting -> PlaybackStatus.Reconnecting()
                    else -> fail("The engine should play, but it is $phase")
                }
        }
}

/** One sequence of what can happen. The same [number] tells the same one again. */
@OptIn(ExperimentalCoroutinesApi::class, InternalXvpApi::class)
private class Story(private val scope: TestScope, number: Int) : PlayerEngine.Listener {
    private val random = Random(number)
    private val turns = Turns(random, StandardTestDispatcher(scope.testScheduler))
    private val life = CoroutineScope(Job())

    /** Whether an item can be in the queue twice. */
    private val hasTwins = number % 2 == 1

    /** In some of them one item follows the other quickly. In others there are films, whose place is remembered. */
    private val longest = if (random.nextBoolean()) 60 else 6000
    private val catalog = ('a'..'h').associate { "$it" to randomItem(it) }
    private val engine = SimulatedEngine(life, turns, scope.testScheduler.timeSource) { catalog.getValue(it.id) }
    private val wire = LateWire(engine, turns, onTold = this)
    private val store = Store().takeIf { random.nextBoolean() }
    private val viewer = Viewer(remembers = store != null) { catalog.getValue(it).duration!! }
    private val events = ArrayList<PlayerEvent>()
    private val player =
        XvpPlayer(PlayerCore(wire, PlaybackPreferences(), store, events::add, engine.interpreter, random))

    /** For whoever has to find out what went wrong. */
    val steps = ArrayList<String>()

    private var time = Duration.ZERO

    /** What the engine has said last about each item. */
    private val phases = HashMap<Int, News.Status.Phase>()
    private val shown = HashSet<Int>()
    private val errors = HashMap<Int, XvpException>()

    /** How often each item has got another address. */
    private val versions = HashMap<String, Int>()

    /** The last wish to play that the device has ended. */
    private var stopped = 0

    /** All states that an app has seen since everything was quiet, and how much has happened since then. */
    private val states = arrayListOf(player.state.value)
    private var happenings = 0
    private val mistakes = ArrayList<String>()

    /** How often the viewer has gone elsewhere, and when that was last. */
    private var moves = 0
    private var moved = Duration.ZERO

    private fun randomItem(name: Char): SimulatedItem =
        SimulatedItem(
            duration = STEP * random.nextInt(10..longest),
            loadsIn = STEP * random.nextInt(1..12),
            tracks = Tracks(audio = listOf(Track.Audio("$name")), unsupported = listOf(Track.Audio("no $name"))),
            metadata = Metadata(title = "$name", tags = mapOf("name" to "$name")),
            chapters = listOf(Chapter("$name", Duration.ZERO)),
            error = XvpException.Damaged("$name").takeIf { name >= 'g' },
        )

    init {
        // It runs inside of each change, so it misses nothing.
        val _ = life.launch(Dispatchers.Unconfined) { player.state.collect(::see) }
    }

    /** What an app gets to see, also if it is gone a moment later. */
    private fun see(state: PlayerState) {
        val before = states.last()
        states += state
        val id = state.media?.id ?: return
        val names = listOf(state.metadata.title, state.tracks.audio.singleOrNull()?.id, state.chapters.singleOrNull()?.title)
        if (names.any { it != null && it != id }) mistakes += "$id has $names"
        if (state.duration != null && state.duration != catalog[id]?.duration) mistakes += "$id takes ${state.duration}"
        if (before == state) mistakes += "Nothing is new"
        // Another item has parts of its own, also if it is the same one again.
        if (before.media?.id != id || before.queue.index != state.queue.index) return
        val parts = PARTS.filter { part -> part(before) == part(state) && part(before) !== part(state) }
        if (parts.isNotEmpty()) mistakes += "The same again: ${parts.map { it(state) }}"
    }

    /** Takes its time, and wants one call after the other. */
    private inner class Store : ResumeStore {
        private val places = HashMap<String, Duration>()
        var isBusy = false
            private set

        override suspend fun load(mediaId: String): Duration? = call { places[mediaId] }

        override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) = call {
            if (position == null) places -= mediaId else places[mediaId] = position
        }

        private suspend fun <T> call(answer: () -> T): T {
            check(!isBusy)
            isBusy = true
            try {
                delay(STEP * random.nextInt(0..4))
                return answer()
            } finally {
                isBusy = false
            }
        }
    }

    fun tell() {
        repeat(random.nextInt(4..30)) {
            if (random.nextInt(3) == 0) happen() else repeat(random.nextInt(1..4)) { act() }
            if (random.nextInt(4) > 0) rest()
        }
        rest()
        player.close()
        viewer.stop()
        assertEquals(PlayerState(), player.state.value)
        turns.runAll()
        look()
        lookBack()
        life.cancel()
    }

    // What the viewer does. Nobody has answered the command before that yet.

    private fun act() {
        val place = random.nextInt(-1..6)
        val length = viewer.current?.let(catalog::getValue)?.duration ?: STEP
        val goal = STEP * random.nextInt(0..(length / STEP).toInt())
        when (random.nextInt(22)) {
            0,
            1 -> say("play", { play() }) { play() }
            2,
            3 -> say("pause", { pause() }) { pause() }
            4 -> say("next", { next() }) { next() }
            5 -> {
                val isAtStart = player.position() < 3.seconds
                say("previous", { previous() }) { previous(isAtStart) }
            }
            6 -> say("skipTo $place", { skipTo(place) }) { skipTo(place) }
            7,
            8 -> say("seekTo $goal", { seekTo(goal) }) { seekTo(goal) }
            9 -> say("seekBy to $goal", { seekBy(goal - position()) }) { seekTo(goal) }
            10 -> {
                val items = randomItems()
                val index = if (items.isEmpty()) 0 else random.nextInt(items.indices)
                val plays = random.nextBoolean()
                val media = items.map(::media)
                val command: XvpPlayer.() -> Unit = { if (plays) play(media, index) else open(media, index) }
                say("open $items $index $plays", command) {
                    // Only the player knows how it mixes.
                    val order = player.state.value.queue.items.map { it.id }
                    assertEquals(items.sorted(), order.sorted())
                    if (!isShuffled) assertEquals(items, order)
                    open(order, if (isShuffled) mixedPlace(items.getOrNull(index), plays) else index, plays)
                }
            }
            11 -> {
                val repeat = Repeat.entries.random(random)
                say("setRepeat $repeat", { setRepeat(repeat) }) { this.repeat = repeat }
            }
            12,
            13,
            14 -> {
                val new = randomEdit(viewer.items)
                say("edit $new", { updateQueue { new.map(::media) } }) { edit(new) }
            }
            15 -> {
                val isForward = random.nextBoolean()
                val command: XvpPlayer.() -> Unit = { if (isForward) stepForward() else stepBack() }
                say("step $isForward", command) { step(isForward, isShown = openItem() in shown) }
            }
            16 -> if (random.nextInt(4) == 0) say("stop", { stop() }) { stop() }
            17 -> {
                val isOn = random.nextBoolean()
                say("setShuffled $isOn", { setShuffled(isOn) }) {
                    player.state.value.queue.run { mix(items.map { it.id }, index) }
                }
            }
            18 -> {
                val skips = random.nextBoolean()
                val command: XvpPlayer.() -> Unit = { updatePreferences { it.copy(skipsFailedItems = skips) } }
                say("skipsFailedItems $skips", command) { this.skips = skips }
            }
            19 -> {
                val part = (goal..goal + 1.seconds).takeIf { random.nextBoolean() }
                // Perhaps playback has just gone back to the start of the last one.
                say("setRepeatedRange $part", { setRepeatedRange(part) }) { this.goal = null }
            }
            20 -> {
                val id = viewer.items.randomOrNull(random) ?: return
                versions[id] = (versions[id] ?: 0) + 1
                say("version ${versions[id]} of $id", { updateQueue { it.items.map { media(it.id) } } }) { change(id) }
            }
            else -> say("setSpeed", { setSpeed(random.nextInt(1..2).toFloat()) }) {}
        }
        repeat(random.nextInt(4)) {
            turns.runOne()
            look()
        }
    }

    /** Where the item [id] is in a mixed queue, now that somebody has opened it. */
    private fun mixedPlace(id: String?, plays: Boolean): Int {
        val state = player.state.value
        val hasWaited = viewer.end == PlaybackStatus.Ended && viewer.plays && viewer.current == id
        // Whoever has waited at its end is one further already, if there is more.
        val goesOn = hasWaited && !plays && state.status != PlaybackStatus.Ended
        return if (goesOn) state.queue.index - 1 else state.queue.index
    }

    /** In every other story, an item can be there twice. */
    private fun randomItems(): List<String> =
        if (hasTwins) List(random.nextInt(0..5)) { "abcg".random(random).toString() }
        else catalog.keys.shuffled(random).take(random.nextInt(0..4))

    private fun randomEdit(items: List<String>): List<String> {
        val place = random.nextInt(0..items.size)
        val new = randomItems().firstOrNull { hasTwins || it !in items }
        return when (random.nextInt(5)) {
            0,
            1 -> items.take(place) + listOfNotNull(new) + items.drop(place)
            2 -> items.filterIndexed { at, _ -> at != place }
            3 -> items.shuffled(random)
            else -> randomItems()
        }
    }

    private fun media(id: String) = Media(uri = "https://example.com/$id?${versions[id] ?: 0}", id = id)

    private fun say(name: String, command: XvpPlayer.() -> Unit, change: Viewer.() -> Unit) {
        steps += "$time $name"
        happenings++
        val moves = viewer.moves
        val before = player.position()
        viewer.here = before.takeIf { openItem() in shown }
        player.command()
        viewer.change()
        if (viewer.moves == moves) assertEquals(before, player.position(), "Nobody has moved, but the position")
        else if (openItem() != null) viewer.goal?.let { assertEquals(it, player.position(), "goal") }
        look()
    }

    private val isShuffled: Boolean
        get() = player.state.value.queue.isShuffled

    // What the world does

    private fun happen() {
        when (random.nextInt(10)) {
            0 -> meet("stall") { stall() }
            1 -> meet("disconnect") { disconnect() }
            2,
            3 -> meet("recover") { recover() }
            4 -> {
                val reason = listOf(PauseReason.OtherApp, PauseReason.Background).random(random)
                meet("interrupt $reason") { interrupt(reason) }
            }
            5 -> meet("endInterruption") { endInterruption() }
            6 -> meet("unplugHeadphones") { unplugHeadphones() }
            7 -> {
                val error = if (random.nextBoolean()) XvpException.Network() else XvpException.Damaged("later")
                meet("fail $error") { fail(error) }
            }
            else -> pass(if (random.nextInt(4) == 0) random.nextInt(300) else random.nextInt(20))
        }
    }

    private fun meet(name: String, event: SimulatedEngine.() -> Unit) {
        steps += "$time $name"
        happenings++
        engine.event()
        look()
    }

    private fun pass(count: Int) {
        // Now and then even what is due takes its time.
        val isLate = random.nextInt(4) == 0
        steps += "$time pass ${STEP * count}${if (isLate) " late" else ""}"
        if (isLate) viewer.goal = null else rest()
        repeat(count) {
            if (viewer.plays && viewer.hold == null && openItem() != null) viewer.goal = null
            time += STEP
            happenings++
            scope.advanceTimeBy(STEP)
            scope.runCurrent()
            if (!isLate) rest()
            else
                repeat(random.nextInt(4)) {
                    turns.runOne()
                    look()
                }
        }
    }

    // What the engine says. The viewer hears it a moment before the player.

    private fun openItem(): Int? = wire.open?.opening?.item

    private fun lastMove(): Int =
        wire.said.asReversed().firstNotNullOfOrNull {
            when (it) {
                is Wire.Open -> it.opening.item
                is Wire.Send ->
                    when (val command = it.command) {
                        is Command.Seek -> command.number
                        is Command.Step -> command.number
                        is Command.Follow -> command.number
                        else -> null
                    }
                else -> null
            }
        } ?: 0

    override fun onNews(news: News) {
        val isOpen = news.item == openItem()
        viewer.here = player.position().takeIf { openItem() in shown }
        if (news is News.Ready && isOpen) {
            shown += news.item
            viewer.isReady()
        }
        if (news is News.Followed && isOpen) {
            // Whoever has gone elsewhere since then sees that, and a part that repeats begins again.
            if (news.number == lastMove()) {
                if (player.state.value.repeatedRange == null) viewer.ended(goesOn = true)
                // By now the next item can have played for a while.
                viewer.goal = null
            }
        }
        if (news !is News.Status) return
        phases[news.item] = news.phase
        // Otherwise the viewer has gone elsewhere in the meantime.
        if (!isOpen || news.number != lastMove()) return
        if (news.phase == News.Status.Phase.Ended) viewer.ended()
        if (news.phase == News.Status.Phase.Failed) viewer.failed(errors.getValue(news.item))
    }

    override fun onFailed(item: Int, number: Int, error: XvpException) {
        errors[item] = error
        if (item != openItem()) return
        // Whoever moves now opens the item anew, and that saves the place before the player says that it has failed.
        viewer.here = player.position().takeIf { item in shown }
        viewer.leave()
    }

    override fun onRecovered(item: Int, error: XvpException): Unit = Unit

    override fun onUseless(news: News.Useless, error: XvpException): Unit = Unit

    override fun onHeld(reason: PauseReason?) {
        viewer.hold = reason
    }

    override fun onStopped(wish: Int, reason: PauseReason) {
        // Otherwise the viewer has pressed a button in the meantime.
        if (wish != wire.said.filterIsInstance<Wire.Play>().last().wish) return
        stopped = wish
        viewer.stopped(reason)
    }

    override fun onAudioDeviceLost(): Unit = Unit

    // What there is to see

    /** Whatever may still be on its way. */
    private fun look() {
        if (viewer.moves != moves) {
            moves = viewer.moves
            moved = time
        }
        assertEquals(emptyList(), mistakes)
        val state = player.state.value
        assertEquals(viewer.items, state.queue.items.map { it.id }, "queue")
        assertEquals(viewer.index, state.queue.index, "index")
        assertEquals(viewer.current, state.media?.id, "item")
        // What the viewer wants is there at once.
        val status = state.status
        when {
            viewer.index < 0 -> assertEquals(PlaybackStatus.Idle, status)
            viewer.end != null || !viewer.plays -> assertEquals(viewer.status(null), status)
            viewer.hold != null -> assertEquals(PlaybackStatus.Interrupted(checkNotNull(viewer.hold)), status)
            else -> assertTrue(state.canPause, "It wants to play, but it is $status")
        }
        // Whatever belongs to an item is there with it, and with no other.
        val duration = state.duration
        if (duration != null) assertEquals(viewer.current?.let(catalog::getValue)?.duration, duration)
        val position = player.position()
        assertTrue(position >= Duration.ZERO && position <= (duration ?: Duration.INFINITE), "$position of $duration")
        assertEquals(position, player.progress().position)
    }

    /** Once everybody has heard everything. */
    private fun rest() {
        turns.runAll()
        look()
        assertNoFlicker()
        val state = player.state.value
        val item = openItem()
        val phase = item?.let(phases::get)
        val expected = viewer.status(phase)
        // A seek or the next item may take a moment before somebody sees a spinner.
        val waits = expected == PlaybackStatus.Buffering || expected == PlaybackStatus.Loading && viewer.isSequel
        val isEarly = waits && time - moved < PATIENCE
        if (!isEarly || state.status != PlaybackStatus.Playing) assertEquals(expected, state.status, "status")
        if (phase == News.Status.Phase.Playing || phase == News.Status.Phase.Ended) assertFalse(state.isSeeking)
        // The engine has the same item, and it is where the player says.
        if (item != null && viewer.end !is PlaybackStatus.Failed) {
            assertEquals(state.media, wire.open?.media, "open item")
            val real = engine.position(Int.MIN_VALUE)
            assertTrue(abs(real - player.position().inWholeNanoseconds) < 1_000, "$real, but ${player.position()}")
        }
        // Without an item the player still looks for the place where it begins.
        if (item == null) return
        // Behind a part that repeats, playback goes back to it at once.
        if (state.repeatedRange != null) viewer.goal = null
        viewer.goal?.let { assertEquals(it, player.position(), "position") }
        val isStill = !viewer.plays || viewer.hold != null || viewer.end != null
        if (isStill) viewer.goal = player.position()
        lookBehind(item)
    }

    /** One thing alone never makes a status come, go and come back. */
    private fun assertNoFlicker() {
        val statuses = states.map { it.status }.filterIndexed { at, status -> status != states.getOrNull(at - 1)?.status }
        // The spinner can come at the very moment at which the media is there.
        val isBorder = time - moved == PATIENCE
        // Whoever goes from the end to the end sees it play for no time at all.
        val isEnd = viewer.end == PlaybackStatus.Ended && viewer.goal == player.state.value.duration
        if (happenings <= 1 && !isBorder && !isEnd) assertEquals(statuses.distinct(), statuses, "It flickers")
        happenings = 0
        val last = states.last()
        states.clear()
        states += last
    }

    /** What nobody sees, but what others would notice: the network, and an app that waits for its sound. */
    private fun lookBehind(item: Int) {
        val wish = wire.said.lastOrNull { it is Wire.Play } as? Wire.Play
        val plays = wish != null && wish.isPlaying && wish.wish != stopped
        assertEquals(viewer.plays && viewer.end == null, plays, "wish at the engine")
        // The next item is prepared as soon as the current one can play and the store has answered. Nothing else is.
        if (store?.isBusy == true) return
        val next = viewer.following?.takeIf { it != viewer.index && item in shown }?.let(viewer.items::get)
        val last =
            wire.said.last {
                val command = (it as? Wire.Send)?.command
                it is Wire.Prepare || it is Wire.Open || command is Command.Prepare || command is Command.Follow
            }
        assertEquals(next?.let(::media), (last as? Wire.Prepare)?.media, "prepared item")
    }

    /** Whether the events make sense, now that the player is closed. */
    private fun lookBack() {
        var started: String? = null
        for (event in events) {
            when (event) {
                is PlayerEvent.Started -> {
                    assertEquals(null, started, "Two items at once")
                    started = event.media.id
                }
                is PlayerEvent.Finished -> {
                    if (started != null) assertEquals(started, event.media.id)
                    started = null
                    assertEquals(event.reason == FinishReason.Failed, event.error != null)
                }
                else -> fail("$event")
            }
        }
        assertEquals(null, started, "It has started, but never finished")
        // Whoever goes back from the end sees an item twice in a row.
        val finished = events.filterIsInstance<PlayerEvent.Finished>().map { it.media.id }
        assertEquals(viewer.seen.withoutEchoes(), finished.withoutEchoes())
    }

    private fun List<String>.withoutEchoes() = filterIndexed { at, id -> id != getOrNull(at - 1) }

    private companion object {
        val STEP = 50.milliseconds
        val PATIENCE = 300.milliseconds

        /** What an app compares, and what can be long. */
        val PARTS =
            listOf<(PlayerState) -> Any?>(
                { it.queue.items.ifEmpty { null } },
                { it.metadata.takeIf { data -> data != Metadata() } },
                { it.tracks.takeIf { tracks -> tracks != Tracks() } },
                { it.tracks.audio.ifEmpty { null } },
                { it.tracks.unsupported.ifEmpty { null } },
                { it.chapters.ifEmpty { null } },
                { it.preferences },
            )
    }
}
