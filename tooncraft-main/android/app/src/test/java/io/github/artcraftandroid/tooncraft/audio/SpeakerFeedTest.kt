package io.github.artcraftandroid.tooncraft.audio

import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The speaker's feed makes nothing while the app is out of sight: before, it made 512 frames of
 * sound every 11.6 ms (the speaker's pace) for as long as a scene with sound stayed open, the app in
 * the background too, and the system ended the app for the processor it took there.
 */
class SpeakerFeedTest {
    private class Speaker {
        val made = AtomicInteger()
        val pauses = AtomicInteger()
        val plays = AtomicInteger()
        val paused = java.util.concurrent.atomic.AtomicBoolean(false)

        fun feed() = SpeakerFeed(
            render = { made.incrementAndGet(); ByteArray(2048) },
            // the speaker takes a buffer each 2 ms (quicker than a real one, for a short test)
            write = { check(!paused.get()) { "written while paused" }; Thread.sleep(2) },
            pause = { paused.set(true); pauses.incrementAndGet() },
            play = { paused.set(false); plays.incrementAndGet() },
        )
    }

    private fun madeIn(speaker: Speaker, ms: Long): Int {
        val before = speaker.made.get()
        Thread.sleep(ms)
        return speaker.made.get() - before
    }

    @Test
    fun restingMakesNothingAndFeedsAgainWhenBackInFront() {
        val speaker = Speaker()
        val feed = speaker.feed()
        try {
            val feeding = madeIn(speaker, 300)
            feed.rest(true)
            // the write under way ends first
            Thread.sleep(50)
            val resting = madeIn(speaker, 300)
            feed.rest(false)
            Thread.sleep(50)
            val again = madeIn(speaker, 300)
            println("buffers made in 300 ms: feeding $feeding, resting $resting, back in front $again")
            assertTrue("it feeds the speaker in front ($feeding)", feeding >= 30)
            assertEquals("nothing made while resting", 0, resting)
            assertTrue("it feeds again back in front ($again)", again >= 30)
            assertEquals("paused once", 1, speaker.pauses.get())
            assertEquals("played again once", 1, speaker.plays.get())
        } finally {
            feed.stop(500)
        }
    }

    @Test
    fun stoppingWhileRestingEndsTheThread() {
        val speaker = Speaker()
        val feed = speaker.feed()
        feed.rest(true)
        Thread.sleep(50)
        val started = System.nanoTime()
        feed.stop(500)
        val ms = (System.nanoTime() - started) / 1_000_000
        println("stopped while resting in $ms ms")
        assertTrue("stopped at once ($ms ms)", ms < 200)
        assertEquals("not played again", 0, speaker.plays.get())
    }
}
