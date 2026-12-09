import ConstructShared
import SwiftUI

/// The chat itself, the first screen of the Chat page: a new chat with its greeting, or the chat that was opened.
/// The bar has the history button at its start, then what the app adds, and New chat at its end, and for a saved chat a
/// menu to delete it.
struct ChatThreadScreen<BarExtra: View>: View {
    let state: ChatState
    let thread: ChatThread
    let actions: ChatActions
    let openSettings: () -> Void
    let barExtra: BarExtra
    @State private var confirmDelete = false

    var body: some View {
        Group {
            if thread.loading {
                ProgressView("Loading the conversation")
            } else if thread.loadFailed {
                InlineNotice(text: "The conversation cannot be shown: the connection was lost.", error: true)
                    .padding(ConstructTheme.Space.large)
                    .frame(maxHeight: .infinity, alignment: .top)
            } else if thread.messages.isEmpty && thread.reply == nil {
                ChatWelcomeScreen(name: state.name)
            } else {
                ChatMessagesScreen(state: state, thread: thread, actions: actions, openSettings: openSettings)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .safeAreaInset(edge: .bottom, spacing: ConstructTheme.Space.none) { footer }
        .background(ConstructTheme.color(.background))
        .toolbar {
            ToolbarItemGroup(placement: .navigationBarLeading) {
                Button(action: actions.openHistory) {
                    FeatureIcon("ChatHistory")
                }
                .accessibilityLabel("Chat history")
                barExtra
            }
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                if !thread.id.isEmpty && !thread.loading && !thread.loadFailed {
                    Menu {
                        Button("Delete", role: .destructive) { confirmDelete = true }
                    } label: {
                        FeatureIcon("ChatMore")
                    }
                    .accessibilityLabel("Conversation actions")
                    .disabled(state.answering || state.deleting)
                }
                Button(action: actions.newChat) {
                    FeatureIcon("ChatNew")
                }
                .accessibilityLabel("New chat")
                .disabled(state.answering || state.deleting)
            }
        }
        .alert("Delete this conversation?", isPresented: $confirmDelete) {
            Button("Cancel", role: .cancel) {}
            Button("Delete", role: .destructive) { actions.delete(thread.id) }
        } message: {
            Text(deleteWarning)
        }
    }

    private var deleteWarning: String {
        let removed = "This removes the conversation and its messages"
        if thread.origin == .phone { return "\(removed)." }
        return "\(removed) from the phone and, at the next sync, from the computer."
    }

    private var footer: some View {
        let available = !thread.loading && !thread.loadFailed
        return VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            if available && !state.modelReady {
                InlineNotice(
                    text: state.modelReadFailed
                        ? "The model settings could not be read."
                        : "No model is set yet. Set one in Settings to chat.",
                    error: state.modelReadFailed,
                    actions: [.init(title: "Open Settings", run: openSettings)]
                )
            }
            if available && thread.keyNote {
                InlineNotice(text: state.keyNote)
            }
            ChatComposerScreen(state: state, actions: actions, available: available)
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.top, ConstructTheme.Space.small)
        .background(ConstructTheme.color(.background))
    }
}
