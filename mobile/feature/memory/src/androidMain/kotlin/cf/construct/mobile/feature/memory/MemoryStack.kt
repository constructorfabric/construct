package cf.construct.mobile.feature.memory

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.core.SeekableTransitionState
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.IntOffset
import kotlinx.coroutines.launch
import kotlin.coroutines.cancellation.CancellationException

/** How long a page takes to slide in or out. */
private const val SLIDE_MS = 300

/** How far the page under moves while the one over it slides: a quarter of the width, as Android's own pages do. */
private const val UNDER_SHIFT = 4

/**
 * The list with the pages the person opened stacked over it. A page slides in from the end over the one under it and
 * slides out again on Back: the bar's arrow calls [onBack], and the system's back gesture shows the page under while it
 * is held, goes back when it is let go and stays when it is cancelled. Each page keeps its own state while another is
 * over it, so the one under shows where the person left it; a page that is closed forgets it. [content] draws the
 * list for no page, or the last of the pages it is given.
 */
@Composable
internal fun MemoryStack(
    pages: List<ThingPage>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable (List<ThingPage>) -> Unit,
) {
    val path = pages.map { it.id }
    // The pages open now: a gesture cancelled after they changed (a sync forgot a thing) goes back to these, not to
    // the ones open when it began.
    val open by rememberUpdatedState(path)
    val stack = remember { SeekableTransitionState(path) }
    val scope = rememberCoroutineScope()
    val saved = rememberSaveableStateHolder()
    // The pages of each path drawn, so that a page that was closed still draws while it slides away.
    val drawn = remember { mutableMapOf<List<String>, List<ThingPage>>() }
    drawn[path] = pages
    LaunchedEffect(path) {
        if (stack.currentState != path || stack.targetState != path) stack.animateTo(path)
        // Once still, the closed pages are gone: their state is forgotten, so a page opened again starts at its top.
        drawn.keys.filterNot { path.startsWith(it) }.forEach { closed ->
            drawn.remove(closed)
            saved.removeState(stateKey(closed))
        }
    }
    PredictiveBackHandler(enabled = path.isNotEmpty()) { gesture ->
        val under = path.dropLast(1)
        try {
            gesture.collect { stack.seekTo(it.progress, under) }
            onBack()
        } catch (cancelled: CancellationException) {
            scope.launch { stack.animateTo(open) }
            throw cancelled
        }
    }
    rememberTransition(stack).AnimatedContent(
        modifier = modifier,
        transitionSpec = { slide(forward = targetState.size > initialState.size) },
        contentKey = { it },
    ) { shown ->
        saved.SaveableStateProvider(stateKey(shown)) {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                content(if (path.startsWith(shown)) pages.take(shown.size) else drawn[shown].orEmpty())
            }
        }
    }
}

/** A page opened slides in over the one under it, which moves a little; a page closed slides out over it. */
private fun slide(forward: Boolean): ContentTransform {
    val spec = tween<IntOffset>(SLIDE_MS)
    return if (forward) {
        slideInHorizontally(spec) { it } togetherWith slideOutHorizontally(spec) { -it / UNDER_SHIFT }
    } else {
        (slideInHorizontally(spec) { -it / UNDER_SHIFT } togetherWith slideOutHorizontally(spec) { it })
            .apply { targetContentZIndex = -1f }
    }
}

private fun List<String>.startsWith(prefix: List<String>) = size >= prefix.size && subList(0, prefix.size) == prefix

private fun stateKey(path: List<String>) = "memory/" + path.joinToString("/")
