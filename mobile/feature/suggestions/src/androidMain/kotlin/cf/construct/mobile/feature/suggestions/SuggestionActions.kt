package cf.construct.mobile.feature.suggestions

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.AlertTone
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignAlert
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignField
import cf.construct.mobile.core.designsystem.Spacing

/** What a press on the card's buttons does. The page gives the holder's; a screen that only reads leaves them out. */
class SuggestionActions(
    val onRun: (String) -> Unit = {},
    val onClose: () -> Unit = {},
    val onDismiss: () -> Unit = {},
    /** The words of the card's field changed. */
    val onWords: (String) -> Unit = {},
    /** The words of the field go to the computer. */
    val onSend: () -> Unit = {},
)

/**
 * The buttons of a card: one for each option Construct can run ("Do it"), then Close and Dismiss. A press is written
 * down on the phone and goes to the computer at the next sync, so the buttons are off while one waits, and the card
 * says what it waits for. A refusal of the computer is shown above the buttons, and the person may press again. Where
 * the computer takes the person's words, the field for them is above the buttons.
 */
@Composable
internal fun Buttons(
    card: SuggestionCard,
    actions: SuggestionActions,
) {
    if (card.waiting) {
        DesignAlert("Waiting for the computer: ${card.waitingFor}", tone = AlertTone.Info) {
            if (card.waitingWords.isNotEmpty()) {
                Text(card.waitingWords, color = MaterialTheme.colorScheme.onBackground)
            }
            Text(
                "It goes at the next sync, and the computer does it then.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
    if (card.refused.isNotEmpty()) DesignAlert(card.refused, tone = AlertTone.Warning)
    val words = card.words
    if (words != null && !card.waiting) Words(card, words, actions)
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

/**
 * The field for the person's words, a reply to the run or what to do, with its Send button, which stays in sight above
 * the keyboard while the person writes.
 */
@Composable
private fun Words(
    card: SuggestionCard,
    words: SuggestionWords,
    actions: SuggestionActions,
) {
    val send = remember { BringIntoViewRequester() }
    var writing by remember { mutableStateOf(false) }
    val keyboard = WindowInsets.ime.getBottom(LocalDensity.current)
    LaunchedEffect(writing, keyboard, card.draft) { if (writing) send.bringIntoView() }
    Column(
        Modifier.onFocusChanged { writing = it.hasFocus },
        verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        DesignField(
            words.label,
            card.draft,
            actions.onWords,
            placeholder = words.placeholder,
            hint = words.hint,
            lines = WORDS_LINES,
        )
        if (card.tooLong) {
            Text(
                card.tooLongText,
                color = MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        DesignButton(
            "Send",
            actions.onSend,
            Modifier.fillMaxWidth().bringIntoViewRequester(send),
            enabled = card.canSend,
        )
    }
}

/** How many lines the field for the person's words grows to; a longer text scrolls inside it. */
private const val WORDS_LINES = 8
