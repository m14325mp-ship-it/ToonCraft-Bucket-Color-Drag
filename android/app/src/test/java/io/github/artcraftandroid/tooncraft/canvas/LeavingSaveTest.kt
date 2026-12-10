package io.github.artcraftandroid.tooncraft.canvas

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LeavingSaveTest {
    @Test
    fun goingToTheBackgroundWaitsUntilTheSaveIsOnDisk() {
        val saver = Executors.newSingleThreadExecutor()
        val written = AtomicBoolean(false)
        // a save queued behind one already under way: both are waited for
        saver.execute { Thread.sleep(80) }
        val save = saver.submit {
            Thread.sleep(80)
            written.set(true)
        }
        assertTrue(LeavingSave.waitAtMost(save, 5_000))
        assertTrue("the save ended before the wait did", written.get())
        saver.shutdown()
    }

    @Test
    fun aFailedSaveEndsTheWaitToo() {
        val saver = Executors.newSingleThreadExecutor()
        val save = saver.submit { error("no space left on device") }
        assertTrue(LeavingSave.waitAtMost(save, 5_000))
        saver.shutdown()
    }

    @Test
    fun aSaveThatNeverEndsHoldsTheAppNoLongerThanTheWait() {
        val saver = Executors.newSingleThreadExecutor()
        val stuck = CountDownLatch(1)
        val save = saver.submit { stuck.await() }
        val started = System.nanoTime()
        assertFalse(LeavingSave.waitAtMost(save, 150))
        val waited = TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started)
        assertTrue("waited $waited ms", waited in 150L..1_500L)
        stuck.countDown()
        saver.shutdown()
    }
}
