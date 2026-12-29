import ConstructShared
import SwiftUI

struct ChatMessagesScreen: View {
    let state: ChatState
    let thread: ChatThread
    let actions: ChatActions
    let openSettings: () -> Void
    /// Whether the end of the chat is in sight.
    @State private var atEnd = true

    var body: some View {
        let visibleReply = Self.visibleReply(thread.reply, modelReady: state.modelReady)
        GeometryReader { space in
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                        if thread.continued {
                            InlineNotice(text: thread.continuedNote, icon: "ChatPhone")
                        }
                        // A row's first message is its identity: messages are only ever added at the end or grown.
                        ForEach(ChatStateKt.threadRows(messages: thread.messages), id: \.first) { row in
                            let emphasized = ChatStateKt.isMoving(
                                row: row,
                                messages: thread.messages,
                                answering: state.answering
                            )
                            switch onEnum(of: row) {
                            case .message(let one):
                                ChatMessageRow(
                                    message: one.message,
                                    bubbleWidth: (space.size.width - 2 * ConstructTheme.Space.large)
                                        * ConstructTheme.ControlSize.bubbleWidth,
                                    emphasized: emphasized
                                )
                            case .tools(let run):
                                ToolRun(run: run, emphasized: emphasized)
                            }
                        }
                        if state.answering && thread.messages.last?.role == .user {
                            AnswerStarting()
                        }
                        if let reply = visibleReply {
                            replyNotice(reply)
                        }
                        if state.deleteFailed {
                            InlineNotice(text: "The conversation could not be deleted.", error: true)
                        }
                        Color.clear.frame(height: ConstructTheme.Space.none).id("end")
                    }
                    .padding(ConstructTheme.Space.large)
                    .background {
                        GeometryReader { content in
                            let end = content.frame(in: .named("chat")).maxY
                            Color.clear.onChange(of: end <= space.size.height + ConstructTheme.ControlSize.touch) {
                                atEnd = $0
                            }
                        }
                    }
                }
                .coordinateSpace(name: "chat")
                .scrollDismissesKeyboard(.interactively)
                .onAppear { reader.scrollTo("end", anchor: .bottom) }
                .onChange(of: thread.id) { _ in reader.scrollTo("end", anchor: .bottom) }
                .onChange(of: newest) { [newest] now in
                    // The person's own message and its answer are followed to the end; a line of a sync is only when
                    // the end is in sight, so who reads further up stays there.
                    if newest.answering || now.answering || atEnd { reader.scrollTo("end", anchor: .bottom) }
                }
                .onChange(of: visibleReply.map { onEnum(of: $0) }) { _ in
                    reader.scrollTo("end", anchor: .bottom)
                }
            }
        }
        .textSelection(.enabled)
    }

    private struct Newest: Equatable {
        let messages: [ChatMessage]
        let answering: Bool
    }

    private var newest: Newest { Newest(messages: thread.messages, answering: state.answering) }

    static func visibleReply(_ reply: ChatReply?, modelReady: Bool) -> ChatReply? {
        let isMissing = (reply as? ChatReplyFailed)?.modelMissing == true
        return isMissing && !modelReady ? nil : reply
    }

    @ViewBuilder
    private func replyNotice(_ reply: ChatReply) -> some View {
        let retry = InlineNotice.Action(title: "Try again", run: actions.retry)
        if let failure = reply as? ChatReplyFailed {
            let settings = InlineNotice.Action(title: "Open Settings", run: openSettings)
            InlineNotice(
                text: failure.message,
                error: true,
                actions: (failure.hasSettingsFix ? [settings] : []) + (state.modelReady ? [retry] : [])
            )
        } else {
            InlineNotice(
                text: "Stopped. The part that was written is kept.",
                actions: state.modelReady ? [retry] : []
            )
        }
    }
}

private struct ChatMessageRow: View {
    let message: ChatMessage
    let bubbleWidth: CGFloat
    let emphasized: Bool

    var body: some View {
        switch message.role {
        case .user:
            Text(message.text)
                .foregroundStyle(ConstructTheme.color(.primaryForeground))
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.vertical, ConstructTheme.Space.medium)
                .background(
                    ConstructTheme.color(.primary),
                    in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.large)
                )
                .frame(maxWidth: bubbleWidth, alignment: .trailing)
                .frame(maxWidth: .infinity, alignment: .trailing)
        case .assistant:
            HStack(alignment: .top, spacing: ConstructTheme.Space.medium) {
                AssistantAvatar()
                ChatAnswer(text: message.text)
                    .foregroundStyle(ConstructTheme.color(.foreground))
            }
        case .tool:
            ToolChip(text: message.text, busy: emphasized)
                .padding(.leading, AssistantAvatar.column)
        }
    }
}

/// The round mark that leads an answer.
private struct AssistantAvatar: View {
    /// The width an answer's lead takes, so a line under it starts where the answer's text does.
    static let column = ConstructTheme.ControlSize.tile + ConstructTheme.Space.medium

    var body: some View {
        FeatureIcon("ChatAssistant", size: ConstructTheme.ControlSize.smallIcon)
            .foregroundStyle(ConstructTheme.design(.primaryText))
            .frame(width: ConstructTheme.ControlSize.tile, height: ConstructTheme.ControlSize.tile)
            .background(ConstructTheme.design(.primarySoft), in: Circle())
            .accessibilityHidden(true)
    }
}

/// Shown from the send until the answer's first line: the mark of the answer and a spinner.
private struct AnswerStarting: View {
    var body: some View {
        HStack(spacing: ConstructTheme.Space.medium) {
            AssistantAvatar()
            ProgressView().controlSize(.small)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Construct is answering")
    }
}

/// A tool call as a small pill with its icon, or with a spinner while it is the one the answer is on.
private struct ToolChip: View {
    let text: String
    var busy = false

    var body: some View {
        HStack(spacing: ConstructTheme.Space.extraSmall) {
            if busy {
                ProgressView()
                    .controlSize(.mini)
                    .frame(width: ConstructTheme.ControlSize.smallIcon, height: ConstructTheme.ControlSize.smallIcon)
                    .accessibilityHidden(true)
            } else {
                FeatureIcon("ChatTool", size: ConstructTheme.ControlSize.smallIcon)
            }
            Text(text)
                .font(.system(size: ConstructTheme.TextSize.caption, weight: busy ? .semibold : .regular))
                .fixedSize(horizontal: false, vertical: true)
        }
        .foregroundStyle(ConstructTheme.color(.mutedForeground))
        .padding(.horizontal, ConstructTheme.Space.medium)
        .padding(.vertical, ConstructTheme.Space.extraSmall)
        .background(ConstructTheme.color(.muted), in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.large))
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Tool lines in a row: while the answer is on the newest call, the pill is that call; then the count of tools. A
/// touch on the pill shows or hides the lines.
private struct ToolRun: View {
    let run: ThreadRowTools
    let emphasized: Bool
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            Button { open.toggle() } label: {
                ToolChip(text: emphasized ? run.lines.last ?? run.summary : run.summary, busy: emphasized)
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            if open {
                ForEach(Array(run.lines.enumerated()), id: \.offset) { _, line in
                    ToolChip(text: line)
                }
            }
        }
        .padding(.leading, AssistantAvatar.column)
    }
}

/// Render the agreed inline formatting and simple lists as text arrives.
private struct ChatAnswer: View {
    let text: String

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            ForEach(Array(text.components(separatedBy: "\n").enumerated()), id: \.offset) { _, line in
                if let (marker, content) = listItem(line) {
                    HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.small) {
                        Text(marker)
                            .frame(minWidth: ConstructTheme.ControlSize.smallIcon, alignment: .trailing)
                            .accessibilityHidden(true)
                        Text(ChatAnswerMarkdown.inline(content))
                    }
                } else {
                    Text(ChatAnswerMarkdown.inline(line))
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .environment(\.openURL, OpenURLAction { url in
            ChatAnswerMarkdown.isWebLink(url) ? .systemAction : .discarded
        })
        .accessibilityElement(children: .combine)
    }

    private func listItem(_ line: String) -> (String, String)? {
        let parts = line.trimmingCharacters(in: .whitespaces).split(separator: " ", maxSplits: 1)
        guard parts.count == 2, let marker = parts.first else { return nil }
        if ["-", "*", "+"].contains(marker) { return ("•", String(parts[1])) }
        if marker.hasSuffix("."), Int(marker.dropLast()) != nil { return (String(marker), String(parts[1])) }
        return nil
    }
}

enum ChatAnswerMarkdown {
    static func inline(_ line: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        guard let rendered = try? AttributedString(markdown: line, options: options) else {
            return AttributedString(line)
        }
        return rendered.runs.reduce(into: AttributedString()) { result, run in
            var segment = AttributedString(rendered[run.range])
            if let url = run.link, !isWebLink(url) {
                segment.link = nil
            }
            result += segment
        }
    }

    static func isWebLink(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), let host = url.host, !host.isEmpty else { return false }
        return scheme == "http" || scheme == "https"
    }
}
