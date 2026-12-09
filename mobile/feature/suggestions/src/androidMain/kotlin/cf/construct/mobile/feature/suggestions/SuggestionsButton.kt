package cf.construct.mobile.feature.suggestions

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.DesignIconButton
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tone

/**
 * The button in the bar over a chat that opens the suggestions. A count of the new ones sits on it; a screen reader
 * hears it in the name of the button.
 */
@Composable
fun SuggestionsButton(
    newCount: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val name = if (newCount > 0) "Suggestions, $newCount new" else "Suggestions"
    Box(modifier) {
        DesignIconButton(SuggestionIcons.suggestions, name, onClick, tint = MaterialTheme.colorScheme.onBackground)
        if (newCount > 0) {
            Badge(
                text = if (newCount > MAX_SHOWN) "$MAX_SHOWN+" else newCount.toString(),
                // The number is in the name of the button, so the badge is not read a second time.
                modifier = Modifier.align(Alignment.TopEnd).padding(top = Spacing.XS.dp).clearAndSetSemantics {},
                tone = Tone.Primary,
                compact = true,
            )
        }
    }
}

private const val MAX_SHOWN = 9
