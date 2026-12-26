package com.xvpfoundation.xvp.media3

import android.os.Looper
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import com.xvpfoundation.xvp.Media
import com.xvpfoundation.xvp.XvpPlayer

/**
 * This player as a `Player` of Media3, for an app that has a `MediaSession` of Media3, its UI or a library built on it.
 * Use it on the thread of [looper], as Media3 asks: another thread gets an [IllegalStateException]. Releasing it closes
 * nothing: the player stays yours. If you forget to release it, it ends together with the player.
 *
 * It has the habits of Media3 and not those of XVP. A list that is set waits for `prepare`. `stop` keeps the list.
 * `play` after the end or after an error only remembers the wish, until a seek or `prepare`. You can go on using the
 * [XvpPlayer] itself, also from other threads. The `Player` shows what that does as soon as [looper] comes to it.
 *
 * `onMetadata` stays silent. What a stream says about a moment arrives in the `onEvent` of the [XvpPlayer].
 *
 * Once the [XvpPlayer] is closed, `prepare` ends in an error with the code `ERROR_CODE_FAILED_RUNTIME_CHECK`.
 *
 * It stands on a part of Media3 that can change with every minor version, and this one is made for Media3 1.11. Before
 * your app moves on to a newer one, look for a newer XVP.
 *
 * ### In the background
 *
 * A service of Media3 keeps the player going when nobody sees the app. It brings the notification, the lock screen and
 * the keys of a headset:
 * ```
 * class PlaybackService : MediaSessionService() {
 *     private val player by lazy { (application as MyApp).player } // The one that the screens show.
 *     private lateinit var session: MediaSession
 *
 *     @OptIn(DelicateXvpApi::class)
 *     override fun onCreate() {
 *         super.onCreate()
 *         player.setPlaysInBackground(true)
 *         session = MediaSession.Builder(this, player.asMedia3Player()).build()
 *     }
 *
 *     override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session
 *
 *     @OptIn(DelicateXvpApi::class)
 *     override fun onDestroy() {
 *         session.player.release()
 *         session.release()
 *         player.setPlaysInBackground(false)
 *         super.onDestroy()
 *     }
 * }
 * ```
 * It is there as long as a `MediaController` is connected or something plays. So connect one in `onStart` of each screen
 * that can start something, and release it in `onStop`. The manifest needs this. The viewer has to permit nothing:
 * ```
 * <uses-permission android:name="android.permission.FOREGROUND_SERVICE" />
 * <uses-permission android:name="android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK" />
 *
 * <service
 *     android:name=".PlaybackService"
 *     android:exported="true"
 *     android:foregroundServiceType="mediaPlayback">
 *     <intent-filter>
 *         <action android:name="androidx.media3.session.MediaSessionService" />
 *     </intent-filter>
 * </service>
 * ```
 * If the viewer swipes the app away, what plays goes on. For silence, override `onTaskRemoved` and call
 * `pauseAllPlayersAndStopSelf()` there.
 *
 * Without Media3, the artifact `xvp-android-session` does the same in one line. Take one of the two for a player. With
 * both, Android shows two.
 */
public fun XvpPlayer.asMedia3Player(looper: Looper = Looper.getMainLooper()): Player = Media3Player(this, looper)

/**
 * The same item for XVP, with address, ID, titles, artwork, clip, subtitles and MIME type. Everything else stays
 * behind, such as a license or ads: XVP finds the ads of a stream in the stream.
 */
public fun MediaItem.toMedia(): Media = media()
