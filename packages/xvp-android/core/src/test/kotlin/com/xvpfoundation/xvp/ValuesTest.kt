package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Typeface
import android.media.AudioDeviceInfo
import android.os.Parcel
import android.os.Parcelable
import java.lang.reflect.Modifier
import java.lang.reflect.ParameterizedType
import java.lang.reflect.Type
import java.lang.reflect.WildcardType
import java.net.JarURLConnection
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertContains
import kotlin.test.assertEquals
import kotlin.test.assertFails
import kotlin.test.assertFailsWith
import kotlin.test.assertNotEquals
import kotlin.test.assertSame
import kotlin.test.assertTrue
import kotlin.text.Charsets.ISO_8859_1
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.shadows.AudioDeviceInfoBuilder
import org.robolectric.util.ReflectionHelpers

/**
 * Finds all classes with @Immutable by itself, also new ones, and changes one property of them after the other. A new
 * class has nothing to do here, unless it has a property of a new type, or a text that may appear in a log.
 */
@RunWith(RobolectricTestRunner::class)
class ValuesTest {

    @Test
    fun equalsAndHashCodeNoticeEachProperty() = forEachValue { value ->
        val same = Value(value.type).first
        assertEquals(value.first, same)
        assertEquals(value.first.hashCode(), same.hashCode())
        assertNotEquals(value.first, Any())
        for (property in value.properties) {
            val changed = value.with(property)
            assertNotEquals(value.first, changed, "$property")
            assertNotEquals(changed, value.first, "$property")
            assertNotEquals(value.first.hashCode(), changed.hashCode(), "$property")
        }
    }

    @Test
    fun aCopyChangesWhatIsSaidAndKeepsTheRest() = forEachValue { value ->
        val copies = value.type.declaredMethods.filter { it.name.startsWith("copy") }
        if (copies.isEmpty()) return@forEachValue
        // Also exercise the overloads for apps built against an earlier version of the SDK.
        val (defaults, explicit) = copies.partition { it.isSynthetic }
        assertEquals(explicit.size, defaults.size)
        assertEquals(value.properties.size, explicit.maxOf { it.parameterCount })
        for (copy in explicit) {
            val size = copy.parameterCount
            val withDefaults = defaults.single { it.parameterCount == size + 3 }
            val arguments = value.properties.take(size).map { it.second }.toTypedArray()
            val nothing = (1 shl size) - 1 // Each bit stands for an argument that is left out.
            for (property in value.properties) {
                val changed = value.with(property)
                val expected = if (property.index < size) changed else value.first
                assertEquals(expected, copy.invoke(value.first, *value.argumentsWith(property).copyOf(size)), "$property")
                assertEquals(changed, withDefaults.invoke(null, changed, *arguments, nothing, null), "$property")
            }
        }
    }

    @Test
    fun aParcelKeepsEachProperty() {
        val types = HashSet<Class<*>>()
        forEachValue { value ->
            if (!Parcelable::class.java.isAssignableFrom(value.type)) return@forEachValue
            types += value.type
            for (one in value.properties.map(value::with) + value.first) assertEquals(one, parceled(one as Parcelable))
        }
        val all = listOf(Media::class, SubtitleFile::class, Chapter::class, Marker::class, Cmcd::class, PlaybackPreferences::class)
        assertEquals(all.map { it.java }.toSet<Class<*>>(), types)
    }

    @Test
    fun aParcelKnowsNothingAndForever() {
        val media = Media("film", start = Duration.INFINITE, clip = 1.nanoseconds..Duration.INFINITE)
        assertEquals(media, parceled(media))
        assertEquals(Media("film"), parceled(Media("film")))
        assertEquals(PlaybackPreferences(), parceled(PlaybackPreferences()))
    }

    @Test
    fun aParcelKeepsEachTime() {
        val random = Random(0)
        val times =
            listOf(Duration.ZERO, Duration.INFINITE, -Duration.INFINITE, (-1).nanoseconds, 300_000.days, (-300_000).days) +
                List(200) { random.nextLong().nanoseconds } + List(200) { random.nextLong().milliseconds }
        for (time in times) assertEquals(Marker(MarkerKind.Intro, time), parceled(Marker(MarkerKind.Intro, time)))
    }

    /** As Android does it: it writes the name of the class, and looks for its `CREATOR`. */
    private fun parceled(value: Parcelable): Any? {
        val parcel = Parcel.obtain()
        try {
            parcel.writeParcelable(value, 0)
            parcel.setDataPosition(0)
            return parcel.readParcelable(value.javaClass.classLoader, value.javaClass).also { assertEquals(0, parcel.dataAvail()) }
        } finally {
            parcel.recycle()
        }
    }

    @Test
    fun aLogShowsNoAddressNoHeaderAndNoToken() = forEachValue { value ->
        for (shown in value.properties.map { value.with(it).toString() } + value.first.toString()) {
            assertTrue(SECRET !in shown, shown)
            assertTrue(shown.startsWith(value.type.simpleName + "("), shown)
        }
    }

    @Test
    fun aLogDoesNotMixUpProperties() = forEachValue { value ->
        for (property in value.properties) {
            val shown = value.with(property).toString()
            val forms =
                when (val new = property.second) {
                    is Int -> listOf("$new", "#" + new.toHexString()) // as a number or as a color
                    is Long -> listOf("$new", "${new / 2_000_000_000}s") // Kotlin keeps a Duration in a Long
                    is Boolean, is Float, is Enum<*>, is Duration, in TEXTS -> listOf("$new")
                    else -> continue
                }
            if ("${property.name}=" in shown) {
                assertTrue(forms.any { "${property.name}=$it" in shown }, "$property in $shown")
            }
        }
    }

    @Test
    fun aValueKeepsItsListWhenTheirsChanges() {
        val chapters = mutableListOf(Chapter("One", 0.seconds))
        val headers = mutableMapOf("Authorization" to "Bearer 1")
        val media = Media("film", chapters = chapters, headers = headers)
        chapters += Chapter("Two", 1.seconds)
        headers["Authorization"] = "Bearer 2"
        assertEquals(listOf(Chapter("One", 0.seconds)), media.chapters)
        assertEquals(mapOf("Authorization" to "Bearer 1"), media.headers)
    }

    @Test
    fun nobodyChangesAListThroughACast() {
        val media = Media("film", backups = listOf("other"), headers = mapOf("a" to "b"))
        assertFailsWith<ClassCastException> { (media.backups as MutableList<String>).add("third") }
        // This is what Java does.
        assertFails { java.util.Collections.sort(media.backups) }
        assertFails { ReflectionHelpers.callInstanceMethod<Any>(media.backups, "clear") }
        assertFails { ReflectionHelpers.callInstanceMethod<Any>(media.headers, "clear") }
        assertEquals(listOf("other"), media.backups)
        assertEquals(mapOf("a" to "b"), media.headers)
    }

    @Test
    fun aListIsCopiedOnlyOnce() {
        val media = Media("film", chapters = listOf(Chapter("One", 0.seconds)))
        assertSame(media.chapters, media.copy(title = "Film").chapters)
        assertSame(media.chapters, PlayerState(chapters = media.chapters).chapters)
    }

    @Test
    fun whatIsNoNumberIsRefused() {
        assertFailsWith<IllegalArgumentException> { PlayerState(speed = Float.NaN) }
        assertFailsWith<IllegalArgumentException> { PlayerState(volume = Float.NaN) }
        assertFailsWith<IllegalArgumentException> { Track.Video("1", frameRate = Float.NaN) }
        assertFailsWith<IllegalArgumentException> { SubtitleStyle(scale = Float.NaN) }
    }

    @Test
    fun equalNumbersHaveOneHash() {
        assertEquals(PlayerState(volume = 0f), PlayerState(volume = -0f))
        assertEquals(PlayerState(volume = 0f).hashCode(), PlayerState(volume = -0f).hashCode())
    }

    @Test
    fun anAddressThatIsAnIdIsANumberInALog() {
        val named = Media("https://a.example/1", id = "film 12", title = "Film")
        assertEquals("Media(id=film 12, title=Film)", named.toString())
        val one = Media("https://a.example/1?token=2").toString()
        assertTrue(Regex("""Media\(id=#[0-9a-f]{8}, title=null\)""").matches(one), one)
        assertNotEquals(one, Media("https://a.example/2").toString())
    }

    private fun forEachValue(check: (Value) -> Unit) {
        val types = immutableTypes()
        assertContains(types, Media::class.java)
        assertContains(types, PlaybackStatus.Failed::class.java)
        types.forEach { check(Value(it)) }
    }

    /** Java does not see @Immutable, because it is only in the class files. */
    private fun immutableTypes(): List<Class<*>> {
        val jar = (Media::class.java.getResource("Media.class")!!.openConnection() as JarURLConnection).jarFile
        return jar.entries()
            .toList()
            .filter { it.name.startsWith("com/xvpfoundation/xvp/") && it.name.endsWith(".class") }
            .filter { "Landroidx/compose/runtime/Immutable;" in jar.getInputStream(it).reader(ISO_8859_1).readText() }
            .map { Class.forName(it.name.removeSuffix(".class").replace('/', '.')) }
            .filter { !Modifier.isAbstract(it.modifiers) }
    }
}

/** A property with its place in the constructor, and two different values for it. */
private class Property(val index: Int, val name: String, val first: Any, val second: Any) {
    override fun toString(): String = name
}

/** A class, and all that it needs to make instances that differ in one property. */
private class Value(val type: Class<*>) {
    // It is private if it takes a Duration, because Java does not know that.
    private val constructor =
        type.declaredConstructors.filter { !it.isSynthetic }.maxBy { it.parameterCount }.apply { isAccessible = true }
    private val fields =
        type.declaredFields.filter { !Modifier.isStatic(it.modifiers) }.onEach { it.isAccessible = true }

    val properties: List<Property> = run {
        val types = constructor.genericParameterTypes
        val secret = types.map { samples(it, SECRETS) }
        types.mapIndexed { index, type ->
            // Java does not know the names of parameters, but it sees which field they change.
            val one = secret.map { it.first }.toTypedArray()
            val other = one.clone().also { it[index] = secret[index].second }
            val (before, after) = constructor.newInstance(*one) to constructor.newInstance(*other)
            val name = fields.single { it.get(before) != it.get(after) }.name
            val (first, second) = if (name in SHOWN) samples(type, TEXTS) else secret[index]
            Property(index, name, first, second)
        }
    }

    val first: Any = constructor.newInstance(*properties.map { it.first }.toTypedArray())

    val second: Any
        get() = constructor.newInstance(*properties.map { it.second }.toTypedArray())

    fun with(property: Property): Any = constructor.newInstance(*argumentsWith(property))

    fun argumentsWith(property: Property): Array<Any> =
        properties.map { if (it === property) it.second else it.first }.toTypedArray()
}

private const val SECRET = "token=secret"

/** Every text could be an address, unless its property is in [SHOWN]. */
private val SECRETS = listOf("https://one.example/?$SECRET", "https://two.example/?$SECRET")
private val TEXTS = listOf("one", "two")

/** What a log may show as it is. The first ones are texts, the last ones names from a list. */
private val SHOWN =
    setOf("title", "artist", "album", "label", "language", "languages", "audioLanguages", "mimeType", "text") +
        setOf("scheme", "videoDecoder", "audioDecoder") +
        setOf("kind", "purpose", "reason", "dynamicRange")

private val BITMAPS = List(2) { Bitmap.createBitmap(1, 1 + it, Bitmap.Config.ARGB_8888) }
private val PICTURES =
    BITMAPS.map { CuePicture(1, it, EngineCue.Picture(1, 0.0, 0.0, width = 1.0, height = 1.0, pixels = null)) }
private val ERRORS = listOf(XvpException.Network(), XvpException.Damaged())

/** Two values of a [type] that differ. */
private fun samples(type: Type, texts: List<String>): Pair<Any, Any> {
    fun <T : Any> List<T>.pair() = first() to last()
    return when (type) {
        is WildcardType -> samples(type.upperBounds.single(), texts)
        is ParameterizedType ->
            when (type.rawType) {
                List::class.java -> {
                    val (one, two) = samples(type.actualTypeArguments.single(), texts)
                    listOf(one, one, two) to listOf(two, one, two)
                }
                Map::class.java -> mapOf("name" to texts[0]) to mapOf("name" to texts[1])
                ClosedRange::class.java -> 1.seconds..2.seconds to 1.seconds..3.seconds
                else -> null
            }
        Boolean::class.java -> false to true
        Int::class.java, Int::class.javaObjectType -> 1 to 2
        // Also a Duration, of 10 and of 20 seconds.
        Long::class.java, Long::class.javaObjectType -> 20_000_000_000 to 40_000_000_000
        Float::class.java, Float::class.javaObjectType -> 0.25f to 0.5f
        String::class.java -> texts.pair()
        ByteArray::class.java -> byteArrayOf(1) to byteArrayOf(2)
        Duration::class.java -> 10.seconds to 20.seconds
        Instant::class.java -> Instant.fromEpochSeconds(1) to Instant.fromEpochSeconds(2)
        LongRange::class.java -> 0L..1L to 0L..2L
        Bitmap::class.java -> BITMAPS.pair()
        CuePicture::class.java -> PICTURES.pair()
        Typeface::class.java -> Typeface.SERIF to Typeface.MONOSPACE
        AudioDeviceInfo::class.java -> device(1) to device(2)
        XvpException::class.java -> ERRORS.pair()
        PlaybackStatus::class.java -> PlaybackStatus.Playing to PlaybackStatus.Ended
        SubtitlePreference::class.java -> SubtitlePreference.System to SubtitlePreference.ForcedOnly
        Track::class.java -> Value(Track.Audio::class.java).first to Value(Track.Subtitles::class.java).first
        is Class<*> -> type.enumConstants?.toList()?.pair() ?: Value(type).run { first to second }
        else -> null
    } ?: error("Add two values of $type here")
}

private fun device(id: Int): AudioDeviceInfo =
    AudioDeviceInfoBuilder.newBuilder().build().also {
        val port = ReflectionHelpers.getField<Any>(it, "mPort")
        ReflectionHelpers.setField(ReflectionHelpers.getField<Any>(port, "mHandle"), "mId", id)
    }
