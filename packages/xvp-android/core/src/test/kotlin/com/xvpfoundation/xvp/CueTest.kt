package com.xvpfoundation.xvp

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull

class CueTest {

    @Test
    fun aPlaceIsInsideOfThePicture() {
        val outside = CuePlacement(x = -1f, y = 2f, anchorX = -0.1f, anchorY = 1.1f, size = 7f, alignment = -7f)
        assertEquals(CuePlacement(x = 0f, y = 1f, anchorX = 0f, anchorY = 1f, size = 1f, alignment = 0f), outside)
    }

    @Test
    fun theUsualPlaceIsAtTheBottom() {
        val usual = CuePlacement()
        assertEquals(0.5f to 1f, usual.x to usual.y)
        assertEquals(0.5f to 1f, usual.anchorX to usual.anchorY)
        assertNull(usual.size)
    }

    @Test
    fun whatIsNoNumberIsNoPlace() {
        val no = Float.NaN
        assertFailsWith<IllegalArgumentException> { CuePlacement(x = no) }
        assertFailsWith<IllegalArgumentException> { CuePlacement(y = no) }
        assertFailsWith<IllegalArgumentException> { CuePlacement(anchorX = no) }
        assertFailsWith<IllegalArgumentException> { CuePlacement(anchorY = no) }
        assertFailsWith<IllegalArgumentException> { CuePlacement(size = no) }
        assertFailsWith<IllegalArgumentException> { CuePlacement(alignment = no) }
    }
}
