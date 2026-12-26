package com.xvpfoundation.xvp

/** All that there is to read of a player, of one moment. For the adapter of Media3, which shows it as one. */
@InternalXvpApi
public class PlayerMoment
internal constructor(
    /** What [XvpPlayer.state] says. */
    public val state: PlayerState,
    /** What [XvpPlayer.progress] says. */
    public val progress: Progress,
    /** What [XvpPlayer.cues] says. */
    public val cues: List<Cue>,
    /** Whether somebody wants it to play, also at the end and after a failure. The state does not say it there. */
    public val wantsToPlay: Boolean,
    /** Another one each time that somebody asks to play or to pause, also if nothing is different then. */
    public val presses: Int,
    /** Another one each time that playback goes elsewhere: with a seek, a step or another item. */
    public val jump: Int,
    /** Whether nobody has asked for the last [jump], because the item before was over. */
    public val hasFollowed: Boolean,
    /** Whether nothing will ever play again. */
    public val isClosed: Boolean,
    /** What [XvpPlayer.change] says until something is different. */
    public val number: Long,
    private val order: PlayOrder,
) {
    /** The places of the queue, in the order in which the app has given its items. That is another one if it is mixed. */
    public val given: List<Int>
        get() = order.places
}
