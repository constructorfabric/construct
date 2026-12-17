package cf.construct.mobile.android

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Keeps the open feedback sheet, and what was typed in it, across a turn of the screen. */
internal class FeedbackViewModel(
    private val sender: FeedbackSender,
    private val encoding: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val mutable = MutableStateFlow<FeedbackDraft?>(null)
    val draft: StateFlow<FeedbackDraft?> = mutable
    private var opening = false

    /**
     * Opens the sheet for a shake on [page], with the screenshot [capture] draws, unless the page forbids it or a
     * sheet is open or opening. Call it on the main thread; the page is not drawn for a page that forbids the sheet.
     */
    fun onShake(
        page: Page,
        capture: () -> Capture?,
    ) {
        // Glasshouse is a secure window: no screenshot of it may be kept, so nothing is drawn and no sheet opens.
        if (opening || page == Page.Glasshouse || mutable.value != null) return
        opening = true
        val drawn = capture()
        viewModelScope.launch {
            try {
                val png = drawn?.let { withContext(encoding) { it.png() } }
                mutable.value = FeedbackDraft(sender, png, viewModelScope)
            } finally {
                opening = false
            }
        }
    }

    fun close() {
        mutable.value = null
    }
}
