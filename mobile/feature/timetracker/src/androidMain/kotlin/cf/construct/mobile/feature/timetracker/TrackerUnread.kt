package cf.construct.mobile.feature.timetracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.ui.unit.sp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.ProgressLine
import cf.construct.mobile.core.designsystem.Segmented
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.StackBar
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.model.TrackerSpan

private enum class UnreadMode { ACTIVE, PASSIVE }

/** The apps, chats and websites that Construct cannot read: which one was in front and for how long. */
@Suppress("LongMethod")
@Composable
internal fun UnreadCard(
    unread: UnreadTime,
    span: TrackerSpan,
) {
    var mode by rememberSaveable { mutableStateOf(UnreadMode.ACTIVE) }
    val scale = if (span == TrackerSpan.WEEK) WEEK_SCALE else 1
    val list =
        (
            if (mode ==
                UnreadMode.ACTIVE
            ) {
                unread.active
            } else {
                unread.passive
            }
        ).map { it.copy(minutes = it.minutes * scale) }
    val total = list.sumOf { it.minutes }
    val activeTotal = unread.active.sumOf { it.minutes } * scale
    val passiveTotal = unread.passive.sumOf { it.minutes } * scale
    val colors = LocalDesignColors.current
    val kinds = listOf(UnreadKind.APP to "Apps", UnreadKind.CHAT to "Messenger chats", UnreadKind.SITE to "Websites")
    val tints = listOf(colors.catBlue, colors.catPurple, colors.catTeal)
    TitledCard("Apps Construct can't read") {
        Text(
            "Construct only sees which app, chat or website was in front and for how long, not what's inside.",
            Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
        Segmented(
            listOf(
                UnreadMode.ACTIVE to "Active · ${TrackerText.minutes(activeTotal)}",
                UnreadMode.PASSIVE to "Passive · ${TrackerText.minutes(passiveTotal)}",
            ),
            mode,
            { mode = it },
            Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
        )
        if (total == 0) {
            EmptyState(null, "No ${if (mode == UnreadMode.ACTIVE) "active" else "passive"} time in this period.")
            return@TitledCard
        }
        StackBar(
            kinds.mapIndexed { index, (kind, _) ->
                list.filter { it.kind == kind }.sumOf { it.minutes }.toFloat() to
                    tints[index]
            },
            Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
        )
        val widest = list.maxOf { it.minutes }.toFloat()
        kinds.forEachIndexed { index, (kind, name) ->
            val items = list.filter { it.kind == kind }.sortedByDescending { it.minutes }
            if (items.isEmpty()) return@forEachIndexed
            Row(
                Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.XS.dp),
                horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
            ) {
                Text(
                    name,
                    Modifier.weight(1f),
                    color = MaterialTheme.colorScheme.onSurface,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    TrackerText.minutes(items.sumOf { it.minutes }),
                    color = MaterialTheme.colorScheme.onSurface,
                    fontSize = 13.sp,
                )
            }
            items.forEach { item ->
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                        Text(item.name, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurface)
                        if (item.via.isNotEmpty()) Badge(item.via, tone = Tone.Outline)
                        Text(
                            "${TrackerText.minutes(item.minutes)} · ${item.minutes * PERCENT / total}%",
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            fontSize = 13.sp,
                        )
                    }
                    ProgressLine(item.minutes / widest, color = tints[index])
                }
            }
        }
        Column(Modifier.padding(bottom = Spacing.S.dp)) {}
    }
}

private const val WEEK_SCALE = 4
private const val PERCENT = 100
