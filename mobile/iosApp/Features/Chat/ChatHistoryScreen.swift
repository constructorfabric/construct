import ConstructShared
import SwiftUI

/// The chats, one step below the chat itself: the history button opens it. The chats are in cards by the day they
/// were written, newest first. Opening a chat shows it in the chat page and closes the history.
struct ChatHistoryScreen: View {
    let state: ChatState
    let actions: ChatActions
    @State private var confirmDelete = false

    var body: some View {
        Group {
            if state.listFailed && state.conversations.isEmpty {
                SyncNoticePage {
                    InlineNotice(
                        text: "The conversations cannot be shown.",
                        error: true,
                        actions: [.init(title: "Try again", run: actions.refresh)]
                    )
                    .padding(ConstructTheme.Space.large)
                    .frame(maxHeight: .infinity, alignment: .top)
                }
            } else if state.listLoading && state.conversations.isEmpty {
                SyncNoticePage { ProgressView("Loading conversations") }
            } else if state.conversations.isEmpty {
                SyncNoticePage { empty }
            } else {
                list
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ConstructTheme.color(.background))
        .toolbar {
            ToolbarItemGroup(placement: .navigationBarTrailing) {
                Menu {
                    Button("Delete all", role: .destructive) { confirmDelete = true }
                } label: {
                    FeatureIcon("ChatMore")
                }
                .accessibilityLabel("Chat actions")
                .disabled(state.answering || state.deleting || !state.conversations.contains { $0.origin == .phone })
                Button(action: actions.newChat) {
                    FeatureIcon("ChatCompose")
                }
                .accessibilityLabel("New chat")
                .disabled(state.answering || state.deleting)
            }
        }
        .alert("Delete all conversations?", isPresented: $confirmDelete) {
            Button("Cancel", role: .cancel) {}
            Button("Yes, delete all", role: .destructive) { actions.delete(ChatKt.DELETE_ALL_CONVERSATIONS) }
        } message: {
            Text("Chats started on this phone will be deleted.")
        }
    }

    private var list: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
                SyncNoticeRow()
                if state.listFailed {
                    InlineNotice(
                        text: "The conversations could not be refreshed.",
                        error: true,
                        actions: [.init(title: "Try again", run: actions.refresh)]
                    )
                    .padding(.horizontal, ConstructTheme.Space.large)
                }
                if state.deleteFailed {
                    InlineNotice(text: "The conversations could not be deleted.", error: true)
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.vertical, ConstructTheme.Space.medium)
                }
                LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    ForEach(ChatDays.groups(of: state.conversations)) { group in
                        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                            SectionLabel(group.title)
                            DesignCard {
                                ForEach(Array(group.chats.enumerated()), id: \.element.id) { index, chat in
                                    if index > 0 { RowDivider() }
                                    row(chat)
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.vertical, ConstructTheme.Space.medium)
            }
        }
        .refreshable { actions.refresh() }
        .syncNoticeLabel()
    }

    private func row(_ chat: ConversationSummary) -> some View {
        let shown = state.thread.id == chat.id
        return Button { actions.open(chat) } label: {
            ChatRow(chat: chat, answering: state.answering && shown)
        }
        .buttonStyle(.plain)
        .disabled(state.deleting || (state.answering && !shown))
    }

    @ViewBuilder
    private var empty: some View {
        if #available(iOS 17.0, *) {
            ContentUnavailableView {
                emptyLabel
            } description: {
                VStack(spacing: ConstructTheme.Space.medium) {
                    Text("Start a chat to see it here.")
                    InlineNotice(text: state.keyNote)
                }
            } actions: {
                emptyAction
            }
        } else {
            VStack(spacing: ConstructTheme.Space.medium) {
                emptyLabel
                Text("Start a chat to see it here.")
                    .foregroundStyle(ConstructTheme.color(.mutedForeground))
                InlineNotice(text: state.keyNote)
                    .padding(.horizontal, ConstructTheme.Space.large)
                emptyAction
            }
        }
    }

    private var emptyLabel: some View {
        Label {
            Text("No chats yet").font(.title2.weight(.semibold))
        } icon: {
            FeatureIcon("PageChat", size: ConstructTheme.ControlSize.iconLarge)
        }
    }

    private var emptyAction: some View {
        Button("New chat", action: actions.newChat)
            .buttonStyle(.bordered)
            .disabled(state.answering || state.deleting)
            .accessibilityIdentifier("new-chat-empty-state")
    }
}

/// A chat of the history: its title, the start of its last message and the day, as one button for VoiceOver. The
/// device it was written on is not drawn, but the button's label says it.
private struct ChatRow: View {
    let chat: ConversationSummary
    let answering: Bool

    var body: some View {
        HStack(alignment: .center, spacing: ConstructTheme.Space.medium) {
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                Text(title)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    .foregroundStyle(ConstructTheme.color(.foreground))
                    .lineLimit(1)
                if answering {
                    HStack(spacing: ConstructTheme.Space.extraSmall) {
                        ProgressView().controlSize(.small).accessibilityHidden(true)
                        Text("Answering").fontWeight(.semibold)
                    }
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundStyle(ConstructTheme.color(.mutedForeground))
                } else {
                    Text(preview)
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundStyle(ConstructTheme.color(.mutedForeground))
                        .lineLimit(2)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(day)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundStyle(ConstructTheme.color(.mutedForeground))
                .fixedSize()
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
    }

    private var title: String { chat.title.isEmpty ? "Untitled" : chat.title }

    private var preview: String { chat.preview.replacingOccurrences(of: "\n", with: " ") }

    private var day: String { ChatDays.label(of: chat) }

    private var label: String {
        [title, answering ? "Answering" : preview, day, origin].filter { !$0.isEmpty }.joined(separator: ", ")
    }

    private var origin: String {
        switch chat.origin {
        case .phone: "This phone"
        case .computer: "Desktop"
        case .continued: "Continued"
        }
    }
}
