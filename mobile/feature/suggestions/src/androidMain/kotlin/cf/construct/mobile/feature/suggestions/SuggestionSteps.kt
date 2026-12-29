package cf.construct.mobile.feature.suggestions

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.AlertTone
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignAlert
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.SectionLabel
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.model.StepKind

/**
 * What a card in progress says: that Construct is working on it, and what it has done so far, the last step at the
 * end. The earlier steps of a long run are behind a button above the others. A computer that does not tell leaves only
 * the note.
 */
@Composable
internal fun Working(steps: StepsState) {
    DesignAlert("Construct is working on it.", tone = AlertTone.Info) {
        Text(
            steps.hint,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
    }
    if (!steps.told) return
    var all by rememberSaveable(steps.card) { mutableStateOf(false) }
    val more = steps.moreText(all)
    SectionLabel("What Construct is doing")
    DesignCard {
        if (more.isNotEmpty()) {
            DesignButton(
                more,
                { all = !all },
                Modifier.padding(start = Spacing.XS.dp, top = Spacing.S.dp),
                tone = ButtonTone.Ghost,
                small = true,
            )
        }
        Column(
            Modifier.fillMaxWidth().padding(Spacing.L.dp),
            verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        ) {
            if (steps.starting) {
                Text(
                    "Starting up…",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            for (step in steps.shown(all)) Step(step)
        }
    }
}

/** The words of the coding agent stand out from the lines of what it did, and the person's reply from both. */
@Composable
private fun Step(step: StepLine) {
    when (step.kind) {
        StepKind.TEXT -> {
            Text(step.text, color = MaterialTheme.colorScheme.onBackground)
        }

        StepKind.TOOL -> {
            Text(
                step.text,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }

        StepKind.REPLY -> {
            Text(
                step.text,
                color = MaterialTheme.colorScheme.onBackground,
                style = MaterialTheme.typography.bodySmall,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}
