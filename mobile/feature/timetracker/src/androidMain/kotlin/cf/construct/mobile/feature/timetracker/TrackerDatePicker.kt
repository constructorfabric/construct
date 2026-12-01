package cf.construct.mobile.feature.timetracker

import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import java.time.LocalDate
import java.time.ZoneOffset

/** The calendar of the computer's days, up to today: nothing is counted for the future. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TrackerDatePicker(
    state: TimeTrackerState,
    onPick: (TrackerDay) -> Unit,
    onClose: () -> Unit,
) {
    val limit = state.today?.toLocalDate()
    val picker =
        rememberDatePickerState(
            initialSelectedDateMillis = (state.day ?: state.today)?.toLocalDate()?.let(::utcMillis),
            selectableDates =
                object : SelectableDates {
                    override fun isSelectableDate(utcTimeMillis: Long) =
                        limit == null || utcTimeMillis <= utcMillis(limit)
                },
        )
    DatePickerDialog(
        onDismissRequest = onClose,
        confirmButton = {
            TextButton(
                onClick = {
                    picker.selectedDateMillis?.let { onPick(trackerDayOf(it)) }
                    onClose()
                },
                modifier = Modifier.testTag("tracker-calendar-done"),
            ) { Text("Done") }
        },
        dismissButton = { TextButton(onClick = onClose) { Text("Cancel") } },
    ) {
        DatePicker(picker, Modifier.testTag("tracker-calendar"))
    }
}

private fun utcMillis(date: LocalDate) = date.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()

private fun trackerDayOf(utcMillis: Long): TrackerDay {
    val date =
        java.time.Instant
            .ofEpochMilli(utcMillis)
            .atZone(ZoneOffset.UTC)
            .toLocalDate()
    return TrackerDay(date.year, date.monthValue, date.dayOfMonth)
}

private fun TrackerDay.toLocalDate(): LocalDate? = runCatching { LocalDate.of(year, month, day) }.getOrNull()
