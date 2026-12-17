package cf.construct.mobile.android

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.DesignIcons
import cf.construct.mobile.core.designsystem.SectionLabel
import cf.construct.mobile.core.designsystem.Spacing

private val sheetRadius = 16.dp
private val fieldShape = RoundedCornerShape(6.dp)
private val previewHeight = 150.dp
private val fieldMinHeight = 96.dp

/**
 * The feedback sheet, opened by a shake: a text field, the screenshot of the screen the person was on (attached until
 * removed), a like and a dislike, and Send. It is drawn in the style of the Settings page.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun FeedbackSheet(
    draft: FeedbackDraft,
    onClose: () -> Unit,
) {
    val form by draft.form.collectAsState()
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(
        onDismissRequest = { if (!form.sending) onClose() },
        sheetState = state,
        // The theme's large shapes are pills, which would round the sheet into a dome.
        shape = RoundedCornerShape(topStart = sheetRadius, topEnd = sheetRadius),
        containerColor = MaterialTheme.colorScheme.background,
    ) {
        Column(
            Modifier
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Spacing.L.dp)
                .padding(bottom = Spacing.L.dp),
            verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
        ) {
            Text(
                stringResource(R.string.feedback_title),
                color = MaterialTheme.colorScheme.onBackground,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier.testTag("feedback-title"),
            )
            if (form.phase == FeedbackPhase.Sent) {
                Sent(onClose)
            } else {
                Form(form, draft, onSend = draft::send, onCancel = onClose)
            }
        }
    }
}

@Composable
private fun Form(
    form: FeedbackForm,
    draft: FeedbackDraft,
    onSend: () -> Unit,
    onCancel: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
        SectionLabel(stringResource(R.string.feedback_text_label))
        TextBox(form.text, draft::changeText, stringResource(R.string.feedback_text_hint), !form.sending)
    }
    form.screenshot?.let { Screenshot(it, enabled = !form.sending, onRemove = draft::removeScreenshot) }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
        SectionLabel(stringResource(R.string.feedback_like_label))
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
            Choice(R.string.feedback_like, form.liked == true, Modifier.weight(1f).testTag("feedback-like")) {
                draft.choose(true)
            }
            Choice(R.string.feedback_dislike, form.liked == false, Modifier.weight(1f).testTag("feedback-dislike")) {
                draft.choose(false)
            }
        }
    }
    (form.phase as? FeedbackPhase.Failed)?.let {
        Text(
            stringResource(R.string.feedback_failed, it.reason),
            color = MaterialTheme.colorScheme.error,
            style = MaterialTheme.typography.bodyMedium,
            modifier = Modifier.testTag("feedback-error"),
        )
    }
    Row(horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        DesignButton(
            stringResource(R.string.feedback_cancel),
            onCancel,
            Modifier.weight(1f).testTag("feedback-close"),
            tone = ButtonTone.Outline,
            enabled = !form.sending,
        )
        DesignButton(
            stringResource(if (form.sending) R.string.feedback_sending else R.string.feedback_send),
            onSend,
            Modifier.weight(1f).testTag("feedback-send"),
            enabled = form.canSend,
        )
    }
}

@Composable
private fun Sent(onClose: () -> Unit) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            DesignIcons.check,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.primary,
        )
        Text(
            stringResource(R.string.feedback_sent),
            color = MaterialTheme.colorScheme.onBackground,
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier.testTag("feedback-sent"),
        )
    }
    DesignButton(stringResource(R.string.feedback_done), onClose, Modifier.fillMaxWidth().testTag("feedback-close"))
}

// A multi-line field. `DesignField` and the Settings `FormField` are both single-line with a fixed height, and widening
// two shared parts for one sheet is a change of its own.
@Composable
private fun TextBox(
    value: String,
    onChange: (String) -> Unit,
    placeholder: String,
    enabled: Boolean,
) {
    val scheme = MaterialTheme.colorScheme
    BasicTextField(
        value = value,
        onValueChange = onChange,
        enabled = enabled,
        modifier = Modifier.fillMaxWidth().testTag("feedback-text"),
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = scheme.onBackground),
        cursorBrush = SolidColor(scheme.primary),
        decorationBox = { inner ->
            Box(
                Modifier
                    .fillMaxWidth()
                    .heightIn(min = fieldMinHeight)
                    .clip(fieldShape)
                    .background(scheme.surface)
                    .border(1.dp, scheme.outlineVariant, fieldShape)
                    .padding(Spacing.M.dp),
            ) {
                if (value.isEmpty()) {
                    Text(placeholder, color = scheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
                }
                inner()
            }
        },
    )
}

@Composable
private fun Screenshot(
    png: ByteArray,
    enabled: Boolean,
    onRemove: () -> Unit,
) {
    val image = remember(png) { BitmapFactory.decodeByteArray(png, 0, png.size)?.asImageBitmap() }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
        SectionLabel(stringResource(R.string.feedback_screenshot_label))
        DesignCard(Modifier.testTag("feedback-screenshot")) {
            if (image != null) {
                Image(
                    image,
                    contentDescription = stringResource(R.string.feedback_screenshot_description),
                    modifier = Modifier.fillMaxWidth().heightIn(max = previewHeight).padding(Spacing.M.dp),
                    contentScale = ContentScale.Fit,
                )
            }
            Row(Modifier.fillMaxWidth().padding(Spacing.M.dp), horizontalArrangement = Arrangement.End) {
                DesignButton(
                    stringResource(R.string.feedback_remove),
                    onRemove,
                    Modifier.testTag("feedback-remove-screenshot"),
                    tone = ButtonTone.Destructive,
                    small = true,
                    enabled = enabled,
                )
            }
        }
    }
}

@Composable
private fun Choice(
    label: Int,
    chosen: Boolean,
    modifier: Modifier,
    onClick: () -> Unit,
) {
    DesignButton(
        stringResource(label),
        onClick,
        modifier,
        tone = if (chosen) ButtonTone.Tonal else ButtonTone.Outline,
        icon = if (chosen) DesignIcons.check else null,
    )
}
