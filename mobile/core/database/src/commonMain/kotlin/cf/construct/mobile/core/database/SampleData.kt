package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DocumentState
import cf.construct.mobile.core.model.MemoryFacts

/**
 * Fills an empty copy with the data [FakeConstruct] starts with, so a build that has no sync yet
 * has something to show. A copy that already has a profile, or that came from a computer, is left as it is.
 *
 * @return whether the copy was filled.
 */
fun CopyStore.seedWithSampleData(): Boolean {
    if (memoryVersion() != null || syncRecord().computer != null) return false
    FakeConstruct.seededConversations.forEach { (summary, messages) -> saveConversation(summary, messages) }
    saveFacts(
        MemoryFacts(
            FakeConstruct.seededFacts,
            FakeConstruct.FACTS_VERSION,
            FakeConstruct.seededLinks,
            FakeConstruct.seededLearned,
        ),
    )
    saveDocument(DocumentState(FakeConstruct.seededDocument, null))
    saveSuggestions(SuggestionSample.all)
    return true
}

/**
 * Writes the example profile of the mobile design prototype over the copy's profile, so a debug build can show the
 * Memory tab with the prototype's data for a design review. Its days are counted from now, so it is written afresh at
 * each launch that asks for it. The computer's profile comes back at the first sync of a launch that does not.
 */
fun CopyStore.useExampleMemory() = saveFacts(FakeConstruct.exampleProfile(), forgetToken = true)

/** The ids of the chats [seedSampleContinuableChats] adds: the chat core takes only a UUID, and `c1` is not one. */
const val SAMPLE_COMPUTER_CHAT = "6f1f2c5e-3a7b-4c1d-9e2a-5b8d7c4a1e01"
const val SAMPLE_CONTINUED_CHAT = "6f1f2c5e-3a7b-4c1d-9e2a-5b8d7c4a1e02"

/**
 * Adds a chat of the computer, and with [withFork] the fork the computer made of it, with the ids and times a sync
 * gives, so a build can continue them. A fork is a chat the phone wrote in, so it counts as the key having been used.
 */
fun CopyStore.seedSampleContinuableChats(withFork: Boolean = true) {
    val title = "Pack for the trip"
    val lines =
        listOf(
            ChatMessage(ChatRole.USER, title),
            ChatMessage(ChatRole.ASSISTANT, "Start with the passport and the charger."),
        )
    saveConversation(ConversationSummary(SAMPLE_COMPUTER_CHAT, title, "2026-01-02T07:00:00Z"), lines, timed = true)
    if (withFork) {
        saveConversation(
            ConversationSummary(SAMPLE_CONTINUED_CHAT, title, "2026-01-02T18:30:00Z"),
            lines + ChatMessage(ChatRole.USER, "Add the rain jacket"),
            timed = true,
            continued = true,
        )
    }
}
