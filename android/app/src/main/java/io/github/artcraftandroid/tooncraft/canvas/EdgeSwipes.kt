package io.github.artcraftandroid.tooncraft.canvas

/**
 * How long after it lands (ms) a finger swiped in from an edge is the system's: the system shows its
 * bars for one, never telling the app (its touch goes on to the canvas whole).
 */
internal const val EDGE_SWIPE_MS = 500L

/** How far (dp) a finger goes in from where it landed at an edge to be the system's swipe. */
internal const val EDGE_SWIPE_DP = 24f

/**
 * Where the system takes a finger swiped in from the window's edges: how far in (px) from each
 * (0: no swipe of its from there), how far a swipe goes to be one ([distance]), and the window's size.
 */
internal data class SwipeEdges(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
    val width: Float,
    val height: Float,
    val distance: Float,
)

/**
 * A lone finger landing at an edge where the system takes swipes in: with the canvas full screen its
 * bars hidden, the system shows them for a swipe and the canvas is never told, so its input ([T], in
 * the order it came) is held back until it is plainly no such swipe. Gone in far enough soon enough,
 * it was the system's and none of it is ever let go; held still past [EDGE_SWIPE_MS], lifted short
 * of a swipe (a tap) or joined by another pointer, all of it is let go as it came. The pen's input is
 * never held. One the system calls off is forgotten ([forget]).
 */
internal class EdgeSwipes<T> {
    private var held: MutableList<T>? = null
    private var pointer = -1
    private var swiped = false
    private var edges: SwipeEdges? = null
    private var fromX = 0f
    private var fromY = 0f
    private var landed = 0L

    /** Whether pointer [id]'s input goes by these (it is held, or it was the system's). */
    fun takes(id: Int): Boolean = id == pointer && (held != null || swiped)

    /** Whether input is held back now. */
    val holding: Boolean get() = held != null

    /** When the input held is let go if nothing else let it go first (event time, ms). */
    val due: Long? get() = if (held != null) landed + EDGE_SWIPE_MS else null

    /**
     * The first pointer [id] lands at ([x], [y]) in the window at [time] ms; [input] its landing. What
     * goes on to the canvas now: nothing while it is held.
     */
    fun land(id: Int, x: Float, y: Float, time: Long, finger: Boolean, at: SwipeEdges?, input: T): List<T> {
        forget()
        val inside = at != null && finger &&
            ((at.left > 0f && x <= at.left) || (at.right > 0f && x >= at.width - at.right) ||
                (at.top > 0f && y <= at.top) || (at.bottom > 0f && y >= at.height - at.bottom))
        if (!inside) return listOf(input)
        held = mutableListOf(input)
        pointer = id
        edges = at
        fromX = x
        fromY = y
        landed = time
        return emptyList()
    }

    /** Another pointer lands: what is held goes on first, as it came (one the system took stays its). */
    fun anotherLands(): List<T> = letGo()

    /** Pointer [id] (one [takes] is true of) moves to ([x], [y]) at [time]: what goes on to the canvas now. */
    fun moved(id: Int, x: Float, y: Float, time: Long, input: T): List<T> {
        if (id != pointer || swiped) return if (takes(id)) emptyList() else listOf(input)
        val kept = held ?: return listOf(input)
        kept += input
        if (systemSwipe(x, y, time)) return dropped()
        return if (time - landed >= EDGE_SWIPE_MS) letGo() else emptyList()
    }

    /** Pointer [id] lifts at ([x], [y]) at [time]: a tap or a short stroke goes on whole; the system's swipe, nothing. */
    fun lifted(id: Int, x: Float, y: Float, time: Long, input: T): List<T> {
        if (id != pointer) return listOf(input)
        if (swiped) {
            forget()
            return emptyList()
        }
        val kept = held ?: return listOf(input)
        kept += input
        if (systemSwipe(x, y, time)) {
            forget()
            return emptyList()
        }
        return letGo()
    }

    /** The time ran out ([now], ms): what is held goes on. */
    fun timeUp(now: Long): List<T> = if (held != null && now - landed >= EDGE_SWIPE_MS) letGo() else emptyList()

    /** The system called the touch off (or it went otherwise): nothing held goes on. */
    fun forget() {
        held = null
        swiped = false
        pointer = -1
        edges = null
    }

    private fun letGo(): List<T> {
        val kept = held ?: return emptyList()
        held = null
        pointer = -1
        return kept
    }

    private fun dropped(): List<T> {
        held = null
        swiped = true
        return emptyList()
    }

    /** Whether ([x], [y]) at [time] went in far enough soon enough from an edge it landed at. */
    private fun systemSwipe(x: Float, y: Float, time: Long): Boolean {
        val at = edges ?: return false
        if (time - landed >= EDGE_SWIPE_MS) return false
        return (at.left > 0f && fromX <= at.left && x > fromX + at.distance) ||
            (at.right > 0f && fromX >= at.width - at.right && x < fromX - at.distance) ||
            (at.top > 0f && fromY <= at.top && y > fromY + at.distance) ||
            (at.bottom > 0f && fromY >= at.height - at.bottom && y < fromY - at.distance)
    }
}
