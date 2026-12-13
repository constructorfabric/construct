package cf.construct.mobile.feature.suggestions

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.AlertTone
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignAlert
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.Spacing

/** What a press on the card's buttons does. The page gives the holder's; a screen that only reads leaves them out. */
class SuggestionActions(
    val onRun: (String) -> Unit = {},
    val onClose: () -> Unit = {},
    val onDismiss: () -> Unit = {},
)

/**
 * The buttons of a card: one for each option Construct can run ("Do it"), then Close and Dismiss. A press is written
 * down on the phone and goes to the computer at the next sync, so the buttons are off while one waits, and the card
 * says what it waits for. A refusal of the computer is shown above the buttons, and the person may press again.
 */
@Composable
internal fun Buttons(
    card: SuggestionCard,
    actions: SuggestionActions,
) {
    if (card.waiting) {
        DesignAlert("Waiting for the computer: ${card.waitingFor}", tone = AlertTone.Info) {
            Text(
                "It goes at the next sync, and the computer does it then.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
    if (card.refused.isNotEmpty()) DesignAlert(card.refused, tone = AlertTone.Warning)
    val on = !card.waiting
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
        card.options.forEachIndexed { index, option ->
            DesignButton(
                option.label,
                { actions.onRun(option.id) },
                Modifier.fillMaxWidth(),
                tone = if (index == 0) ButtonTone.Filled else ButtonTone.Tonal,
                enabled = on,
            )
        }
        if (card.canSettle) {
            DesignButton("Close", actions.onClose, Modifier.fillMaxWidth(), tone = ButtonTone.Outline, enabled = on)
            DesignButton("Dismiss", actions.onDismiss, Modifier.fillMaxWidth(), tone = ButtonTone.Ghost, enabled = on)
        }
    }
}
