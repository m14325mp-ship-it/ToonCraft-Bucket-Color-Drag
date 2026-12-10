package io.github.artcraftandroid.tooncraft.canvas

import java.util.concurrent.CancellationException
import java.util.concurrent.ExecutionException
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/**
 * The save made as the app goes out of sight. The system may end an app any moment once it is in
 * the background, and on many devices it soon stops its threads altogether: a save still under way
 * then is lost, and with it everything drawn since the last one. So the app's going to the
 * background waits for that save (at most [WAIT_MS]): while it waits the system still counts the app
 * as leaving, not yet in the background, and leaves it be.
 */
internal object LeavingSave {
    /** The longest the app's going to the background waits for its save. */
    const val WAIT_MS = 4_000L

    /** Waits for [save] to end, [ms] at most: whether it ended (written or failed) in that time. */
    fun waitAtMost(save: Future<*>, ms: Long = WAIT_MS): Boolean = try {
        save.get(ms, TimeUnit.MILLISECONDS)
        true
    } catch (e: TimeoutException) {
        false
    } catch (e: ExecutionException) {
        true
    } catch (e: CancellationException) {
        false
    } catch (e: InterruptedException) {
        Thread.currentThread().interrupt()
        false
    }
}
