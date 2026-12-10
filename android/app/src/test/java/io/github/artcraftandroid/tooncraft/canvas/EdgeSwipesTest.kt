package io.github.artcraftandroid.tooncraft.canvas

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * A finger's input fed as the touch events come (down, moves, up or cancel) through [EdgeSwipes] to
 * a stand-in for the core: what reaches it is what the canvas would paint.
 */
class EdgeSwipesTest {
    // a tablet screen full height, its navigation bar's edge 48 px tall, a swipe 24 dp (2.5 px a dp) in
    private val screen = SwipeEdges(left = 0f, top = 60f, right = 0f, bottom = 60f, width = 1600f, height = 2560f, distance = 60f)

    // the same with going back a swipe in from the sides
    private val gestures = screen.copy(left = 75f, right = 75f)

    private val edges = EdgeSwipes<String>()
    private val canvas = mutableListOf<String>()

    private fun down(x: Float, y: Float, t: Long, at: SwipeEdges = screen, finger: Boolean = true) {
        canvas += edges.land(1, x, y, t, finger, at, "down $x,$y")
    }

    private fun move(x: Float, y: Float, t: Long) {
        canvas += if (edges.takes(1)) edges.moved(1, x, y, t, "move $x,$y") else listOf("move $x,$y")
    }

    private fun up(x: Float, y: Float, t: Long) {
        canvas += if (edges.takes(1)) edges.lifted(1, x, y, t, "up $x,$y") else listOf("up $x,$y")
    }

    private fun cancel() {
        edges.forget()
        canvas += "cancel"
    }

    @Test
    fun aSwipeUpFromTheBottomEdgeLeavesNoStroke() {
        // the system shows its bars for it, never calling the canvas's touch off
        down(800f, 2550f, 0)
        move(800f, 2530f, 16)
        move(800f, 2480f, 33)
        move(800f, 2300f, 50)
        move(800f, 1900f, 80)
        up(800f, 1800f, 100)
        assertEquals(emptyList<String>(), canvas)
        // the next touch is the canvas's as ever
        down(800f, 1000f, 500)
        up(800f, 1000f, 560)
        assertEquals(listOf("down 800.0,1000.0", "up 800.0,1000.0"), canvas)
    }

    @Test
    fun aSwipeTheSystemCallsOffLeavesNoStroke() {
        // going home: the system takes the touch a little way in, and calls it off
        down(800f, 2550f, 0)
        move(800f, 2540f, 16)
        move(800f, 2525f, 33)
        cancel()
        assertEquals(listOf("cancel"), canvas)
        assertNull(edges.due)
    }

    @Test
    fun aSwipeInFromTheTopOrTheSidesLeavesNoStroke() {
        down(800f, 10f, 0)
        move(800f, 200f, 40)
        up(800f, 400f, 90)
        down(5f, 1200f, 1000, gestures)
        move(300f, 1200f, 1060)
        up(500f, 1200f, 1100)
        down(1595f, 1200f, 2000, gestures)
        move(1400f, 1200f, 2050)
        up(1300f, 1200f, 2100)
        assertEquals(emptyList<String>(), canvas)
    }

    @Test
    fun aTapAtTheEdgeStillTaps() {
        down(800f, 2550f, 0)
        move(802f, 2548f, 30)
        assertEquals(emptyList<String>(), canvas)
        up(802f, 2548f, 80)
        assertEquals(listOf("down 800.0,2550.0", "move 802.0,2548.0", "up 802.0,2548.0"), canvas)
        assertNull(edges.due)
    }

    @Test
    fun aStrokeAlongTheEdgeGoesWholeOnceItIsNoSwipe() {
        down(100f, 2550f, 0)
        move(300f, 2545f, 200)
        move(500f, 2540f, 400)
        assertEquals(emptyList<String>(), canvas)
        // its wait run out, it is no swipe of the system's: all of it goes, as it came
        move(700f, 2535f, 500)
        assertEquals(listOf("down 100.0,2550.0", "move 300.0,2545.0", "move 500.0,2540.0", "move 700.0,2535.0"), canvas)
        // and on as it goes, up away from the edge too
        move(700f, 2000f, 520)
        up(700f, 1900f, 540)
        assertEquals("up 700.0,1900.0", canvas.last())
        assertEquals(6, canvas.size)
    }

    @Test
    fun aSlowStrokeUpFromTheEdgeIsTheArtists() {
        down(800f, 2550f, 0)
        move(800f, 2530f, 300)
        move(800f, 2400f, 600)
        assertEquals(listOf("down 800.0,2550.0", "move 800.0,2530.0", "move 800.0,2400.0"), canvas)
    }

    @Test
    fun heldStillItGoesAsItsWaitRunsOut() {
        down(800f, 2550f, 1000)
        assertEquals(1000L + EDGE_SWIPE_MS, edges.due)
        assertEquals(emptyList<String>(), edges.timeUp(1000 + EDGE_SWIPE_MS - 1))
        assertEquals(listOf("down 800.0,2550.0"), edges.timeUp(1000 + EDGE_SWIPE_MS))
        assertNull(edges.due)
        move(800f, 2000f, 1600)
        assertEquals("move 800.0,2000.0", canvas.last())
    }

    @Test
    fun anotherPointerLandingLetsTheHeldOneGoFirst() {
        down(800f, 2550f, 0)
        move(805f, 2545f, 20)
        canvas += edges.anotherLands()
        assertEquals(listOf("down 800.0,2550.0", "move 805.0,2545.0"), canvas)
        assertEquals(false, edges.takes(1))
    }

    @Test
    fun theSystemsSwipeStaysItsWhenAnotherLands() {
        down(800f, 2550f, 0)
        move(800f, 2400f, 30)
        canvas += edges.anotherLands()
        move(800f, 2000f, 60)
        up(800f, 1900f, 90)
        assertEquals(emptyList<String>(), canvas)
    }

    @Test
    fun thePenAndFingersAwayFromTheEdgesAreNeverHeld() {
        down(800f, 2550f, 0, finger = false)
        move(800f, 2000f, 30)
        up(800f, 1900f, 60)
        down(800f, 1200f, 100)
        down(5f, 1200f, 200)
        assertEquals(listOf("down 800.0,2550.0", "move 800.0,2000.0", "up 800.0,1900.0", "down 800.0,1200.0", "down 5.0,1200.0"), canvas)
    }
}
