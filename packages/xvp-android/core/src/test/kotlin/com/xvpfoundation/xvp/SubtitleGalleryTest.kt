package com.xvpfoundation.xvp

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import java.io.File
import kotlin.test.Test
import kotlin.time.Duration.Companion.seconds
import org.junit.Assume.assumeNotNull
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode

/** Subtitles for a person who looks at the pictures. Only with `XVP_SCREENSHOTS=folder`. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@OptIn(InternalXvpApi::class)
class SubtitleGalleryTest {
    private val folder = System.getenv("XVP_SCREENSHOTS")?.let(::File)

    @Test
    fun languages() {
        save("usual", cue("She said that she would be here\nbefore the sun goes down."))
        save("two", cue("- Where are you?"), cue("- Here, behind the old house at the end of the road, by the river."))
        save("second", cue("Wo bist du?"), Cue("Where are you?", 0.seconds, 1.seconds, isSecond = true))
        val arabic = "- أين أنت؟\n- أنا هنا، خلف البيت القديم (قرب النهر).\nHere"
        save("arabic", cue(arabic))
        save("arabicLeft", cue(arabic, CuePlacement(x = 0.1f, anchorX = 0f, alignment = 0f)))
        save("japanese", cue("彼女は「日が沈む前にここへ来る」と言っていました。だから私たちは川のそばの古い家で待っています。"))
        val right = CuePlacement(1f, 0f, 1f, 0f, alignment = 0f, direction = CueDirection.VerticalLeft)
        save("columns", cue("彼女は「日が沈む前に、\nここへ来る。」と言って\nいたー！ OK 2026年", right))
    }

    @Test
    fun looks() {
        val styles =
            listOf(
                CueStyle(0, 4, isBold = true),
                CueStyle(6, 12, isItalic = true),
                CueStyle(14, 18, isBold = true, isItalic = true),
                CueStyle(20, 25, isUnderlined = true),
                CueStyle(30, 37, isStruckThrough = true),
            )
        save("styles", Cue("Bold, italic, both, under and through", 0.seconds, 1.seconds, styles))
        val vertical = CuePlacement(direction = CueDirection.VerticalLeft)
        save("stylesInColumns", Cue("Bold, italic, both, under and through", 0.seconds, 1.seconds, styles, vertical))
        for (edge in SubtitleEdge.entries) {
            val style = SubtitleStyle(edge = edge, backgroundColor = 0)
            save("edge$edge", cue("Here, behind the old house."), style = style)
        }
        save("window", cue("Here, behind the old\nhouse."), style = SubtitleStyle(windowColor = 0x80FF0000.toInt()))
    }

    @Test
    fun places() {
        save(
            "places",
            cue("Top left", CuePlacement(x = 0f, y = 0f, anchorX = 0f, anchorY = 0f)),
            cue("Top right", CuePlacement(x = 1f, y = 0f, anchorX = 1f, anchorY = 0f)),
            cue("Line 3", CuePlacement(y = 0f, anchorY = 0f, line = 3)),
            cue("Middle, half as wide", CuePlacement(y = 0.5f, anchorY = 0.5f, size = 0.5f, alignment = 0f)),
            cue("Usual"),
        )
    }

    private fun save(name: String, vararg cues: Cue, style: SubtitleStyle = SubtitleStyle()) {
        assumeNotNull(folder)
        val bitmap = Bitmap.createBitmap(1280, 720, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.drawColor(0xFF4A7A9A.toInt())
        canvas.drawRect(0f, 400f, 1280f, 720f, Paint().apply { color = 0xFF5E7F3D.toInt() })
        val painter = SubtitlePainter()
        painter.layOut(cues.asList(), Tracks(), style, RectF(0f, 0f, 1280f, 720f), 1280f, 720f, emptyList(), 2f)
        painter.draw(canvas, moved = 1f)
        val file = File(folder, "subtitles/$name.png").apply { parentFile?.mkdirs() }
        file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun cue(text: String, placement: CuePlacement? = null) =
        Cue(text, 0.seconds, 1.seconds, placement = placement)
}
