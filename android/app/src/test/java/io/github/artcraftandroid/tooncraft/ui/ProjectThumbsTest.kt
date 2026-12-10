package io.github.artcraftandroid.tooncraft.ui

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ProjectThumbsTest {
    /**
     * A slow picture (a project read and drawn for it) is made on the pictures' thread: the
     * interface's thread asks what is kept meanwhile and gets its answer at once, then the picture
     * once made, made once per version and size.
     */
    @Test
    fun aSlowPictureIsMadeOffTheInterfacesThreadWhichIsNeverHeld() {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val makes = AtomicInteger()
        val thumbs = ProjectThumbs { id, w, h ->
            makes.incrementAndGet()
            started.countDown()
            release.await(10, TimeUnit.SECONDS)
            "$id $w×$h"
        }
        val worker = thread { thumbs.get("Walk.tsproj", 1u, 48, 27) }
        assertTrue(started.await(5, TimeUnit.SECONDS))
        // the interface's thread, while the picture is being made: not held
        val asked = System.nanoTime()
        assertNull(thumbs.kept("Walk.tsproj", 1u, 48, 27))
        assertTrue(System.nanoTime() - asked < TimeUnit.MILLISECONDS.toNanos(100))
        release.countDown()
        worker.join(5_000)
        assertEquals("Walk.tsproj 48×27", thumbs.kept("Walk.tsproj", 1u, 48, 27))
        assertEquals("Walk.tsproj 48×27", thumbs.get("Walk.tsproj", 1u, 48, 27))
        assertEquals(1, makes.get())
        // a new version or size is made again
        assertNull(thumbs.kept("Walk.tsproj", 2u, 48, 27))
        assertNull(thumbs.kept("Walk.tsproj", 1u, 96, 54))
        thumbs.get("Walk.tsproj", 2u, 48, 27)
        assertEquals(2, makes.get())
    }
}
