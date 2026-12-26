package com.xvpfoundation.xvp

import android.app.ActivityManager.RunningAppProcessInfo
import kotlin.test.Test
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class DeviceWatchTest {

    @Test
    fun anAppWithAWindowIsSeen() {
        assertTrue(isVisible(RunningAppProcessInfo.IMPORTANCE_FOREGROUND))
        assertTrue(isVisible(RunningAppProcessInfo.IMPORTANCE_VISIBLE))
    }

    /** Such as for a download. Otherwise the player would go on behind the home screen while that lasts. */
    @Test
    fun aForegroundServiceAloneIsNotSeen() =
        assertFalse(isVisible(RunningAppProcessInfo.IMPORTANCE_FOREGROUND_SERVICE))

    @Test
    fun anAppBehindTheHomeScreenOrADarkScreenIsNotSeen() {
        assertFalse(isVisible(RunningAppProcessInfo.IMPORTANCE_PERCEPTIBLE))
        assertFalse(isVisible(RunningAppProcessInfo.IMPORTANCE_SERVICE))
        assertFalse(isVisible(RunningAppProcessInfo.IMPORTANCE_TOP_SLEEPING))
        assertFalse(isVisible(RunningAppProcessInfo.IMPORTANCE_CACHED))
    }
}
