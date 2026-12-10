package cf.construct.mobile.feature.suggestions

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.AlertTone
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignAlert
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.SectionLabel
import cf.construct.mobile.core.designsystem.Spacing

/**
 * The card of one suggestion: what it is and who it is from, where it was seen and the words it was made from, what
 * Construct knows about the work, and what Construct can do. A suggestion in progress says that Construct is working
 * on it; a done one shows what the run ended with. A part the suggestion does not have is left off, and a card the
 * computer had to shorten says so at the top.
 *
 * With [canAct] (the computer takes it) each option is a button that calls [onChoose] with its id, and a finished
 * suggestion that is still open has a Close button that calls [onClose]; the buttons wait while [acting], and
 * [failure] says why the last press did not work. Without it the options are only read, as before.
 */
@Composable
fun SuggestionCardScreen(
    card: SuggestionCard,
    modifier: Modifier = Modifier,
    canAct: Boolean = false,
    acting: Boolean = false,
    failure: String = "",
    onChoose: (String) -> Unit = {},
    onClose: () -> Unit = {},
) {
    Column(
        modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(Spacing.L.dp),
        verticalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        Head(card)
        if (card.cut) DesignAlert(CUT_NOTE, tone = AlertTone.Warning)
        if (card.working.isNotEmpty() || card.note == RowNote.WORKING) Working(card)
        if (card.summary.isNotEmpty()) Text(card.summary, color = MaterialTheme.colorScheme.onBackground)
        TimeLines(card)
        Text(card.where, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        if (card.quote.isNotEmpty()) Quote(card.quote)
        if (card.linked.isNotEmpty()) Linked(card.linked)
        Known(card.known)
        if (card.problem.isNotEmpty()) {
            Text(
                card.problem,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        if (card.note != RowNote.NONE && card.note != RowNote.WORKING) {
            Badge(noteText(card.note), tone = noteTone(card.note), dot = true)
        }
        if (card.answer.isNotEmpty()) Answer(card.answer)
        if (card.skills.isNotEmpty()) Skills(card.skills)
        if (canAct) {
            Buttons(card, acting, onChoose, onClose)
        } else {
            Options(card.options)
        }
        if (failure.isNotEmpty()) Failure(failure)
    }
}

@Composable
private fun Head(card: SuggestionCard) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
        Text(
            card.title,
            Modifier.semantics { heading() },
            color = MaterialTheme.colorScheme.onBackground,
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
        )
        Text(card.byline, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Working(card: SuggestionCard) {
    DesignAlert("Construct is working on it.", tone = AlertTone.Info) {
        if (card.working.isNotEmpty()) {
            Text(
                card.working,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

/** The lines Log my time would add, or those no report says are in the tracker. */
@Composable
private fun TimeLines(card: SuggestionCard) {
    if (card.timeLines.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
        Text(
            card.timeNote,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
        for (line in card.timeLines) Text(line, color = MaterialTheme.colorScheme.onBackground)
    }
}

/** The words the suggestion was made from, set apart from what is said about them. */
@Composable
private fun Quote(text: String) {
    DesignCard {
        Text(
            text,
            Modifier.padding(Spacing.L.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            fontStyle = FontStyle.Italic,
        )
    }
}

@Composable
private fun Linked(names: List<String>) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
        Text(
            "Linked to",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
        Text(names.joinToString(", "), color = MaterialTheme.colorScheme.onBackground)
    }
}

@Composable
private fun Known(known: List<SuggestionKnown>) {
    if (known.isEmpty()) return
    SectionLabel("What Construct knows about the work")
    DesignCard {
        known.forEachIndexed { index, item ->
            if (index > 0) RowDivider()
            DesignRow(title = item.name, sub = item.kind)
        }
    }
}

@Composable
private fun Answer(text: String) {
    SectionLabel("Construct’s final message")
    DesignCard {
        Text(text, Modifier.padding(Spacing.L.dp), color = MaterialTheme.colorScheme.onBackground)
    }
}

@Composable
private fun Skills(skills: List<String>) {
    SectionLabel("Skills the run used")
    DesignCard {
        skills.forEachIndexed { index, skill ->
            if (index > 0) RowDivider()
            DesignRow(title = skill)
        }
    }
}

/** What Construct can do about a new suggestion: the name of each option and what it does. */
@Composable
private fun Options(options: List<SuggestionOption>) {
    if (options.isEmpty()) return
    SectionLabel("What Construct can do")
    DesignCard {
        options.forEachIndexed { index, option ->
            if (index > 0) RowDivider()
            DesignRow(title = option.label, sub = option.does.ifEmpty { null }, subMaxLines = OPTION_LINES)
        }
    }
}

/**
 * What the person can press on a card the computer takes calls for: each option of a new suggestion (the computer's
 * "Add as my item" is not offered on the phone), and Close for a finished one that is still open. A card with none of
 * them has no part here.
 */
@Composable
private fun Buttons(
    card: SuggestionCard,
    acting: Boolean,
    onChoose: (String) -> Unit,
    onClose: () -> Unit,
) {
    val options = card.options.filter { it.id != ADD_ITEM_OPTION }
    if (options.isNotEmpty()) {
        SectionLabel("What Construct can do")
        Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
            for (option in options) {
                Column(verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
                    DesignButton(
                        option.label,
                        { onChoose(option.id) },
                        Modifier.fillMaxWidth(),
                        tone = if (option.id == DISMISS_OPTION) ButtonTone.Outline else ButtonTone.Filled,
                        enabled = !acting,
                    )
                    if (option.does.isNotEmpty()) {
                        Text(
                            option.does,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        }
    }
    if (card.closable) DesignButton("Close", onClose, Modifier.fillMaxWidth(), tone = ButtonTone.Tonal, enabled = !acting)
}

/** Why the last press did not work; a screen reader says it when it comes. */
@Composable
private fun Failure(text: String) {
    Text(
        text,
        Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.error,
    )
}

/** How many lines the description of an option may take. */
private const val OPTION_LINES = 4
