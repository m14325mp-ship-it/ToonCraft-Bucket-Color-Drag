package io.github.artcraftandroid.tooncraft.audio

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Feeds the speaker on a thread of its own: [render] makes the next samples and [write] hands them
 * over (waiting while the speaker's buffer is full). While it rests (the app out of sight) it makes
 * nothing and sleeps until woken, the speaker paused ([pause]) before and played again ([play])
 * after, so an app left in the background with a scene that has sound keeps no processor busy.
 * Only the feeding thread touches the speaker, between two writes.
 */
class SpeakerFeed(
    private val render: () -> ByteArray,
    private val write: (ByteArray) -> Unit,
    private val pause: () -> Unit,
    private val play: () -> Unit,
) {
    private val lock = ReentrantLock()
    private val woken = lock.newCondition()
    @Volatile private var running = true
    @Volatile private var resting = false
    private val thread = Thread({ feed() }, "sound output").apply {
        priority = Thread.MAX_PRIORITY
        start()
    }

    /** Rests ([on]) or feeds again. */
    fun rest(on: Boolean) {
        lock.withLock {
            resting = on
            woken.signalAll()
        }
    }

    /** Stops feeding, waiting up to [waitMs] for the thread to end. */
    fun stop(waitMs: Long) {
        lock.withLock {
            running = false
            woken.signalAll()
        }
        thread.join(waitMs)
    }

    private fun feed() {
        while (running) {
            if (resting) {
                pause()
                lock.withLock {
                    while (resting && running) woken.awaitUninterruptibly()
                }
                if (!running) break
                play()
                continue
            }
            write(render())
        }
    }
}
