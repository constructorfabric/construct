import SwiftUI

/// The feedback sheet, opened by a shake: a text field, the screenshot of the screen the person was on (attached
/// until removed, and marked up in the system's Markup), a like and a dislike, and Send.
struct FeedbackScreen: View {
    @ObservedObject var model: FeedbackDraft
    let close: () -> Void
    @State private var markup: MarkupFile?
    @FocusState private var typing: Bool

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    switch model.phase {
                    case .sent: sent
                    default: form
                    }
                }
                .padding(ConstructTheme.Space.large)
            }
            .background(ConstructTheme.color(.background))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Text("Send feedback")
                        .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .accessibilityAddTraits(.isHeader)
                }
                ToolbarItem(placement: .cancellationAction) {
                    Button(model.phase == .sent ? "Done" : "Cancel", action: close)
                        .disabled(model.sending)
                        .accessibilityIdentifier("feedback-close")
                }
            }
        }
        .interactiveDismissDisabled(model.sending)
        .fullScreenCover(item: $markup, onDismiss: readMarkup) { markup in
            ScreenshotMarkup(file: markup.file).ignoresSafeArea()
        }
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                SectionLabel("Your feedback")
                TextField("What would you change?", text: $model.text, axis: .vertical)
                    .lineLimit(4...10)
                    .focused($typing)
                    .padding(ConstructTheme.Space.medium)
                    .background(ConstructTheme.color(.card))
                    .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.large))
                    .overlay(
                        RoundedRectangle(cornerRadius: ConstructTheme.Radius.large)
                            .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
                    )
                    .accessibilityIdentifier("feedback-text")
            }
            if let shot = model.screenshot { screenshot(shot) }
            VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                SectionLabel("How is it? (optional)")
                HStack(spacing: ConstructTheme.Space.medium) {
                    choice("Like", "hand.thumbsup", true)
                    choice("Dislike", "hand.thumbsdown", false)
                }
            }
            if case let .failed(reason) = model.phase {
                InlineNotice(text: "The feedback was not sent: \(reason)", error: true)
            }
            Button {
                typing = false
                Task { await model.send() }
            } label: {
                Group {
                    if model.sending { ProgressView() } else { Text("Send") }
                }
                .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch)
            }
            .buttonStyle(.borderedProminent)
            .disabled(!model.canSend)
            .accessibilityIdentifier("feedback-send")
        }
    }

    private var sent: some View {
        VStack(spacing: ConstructTheme.Space.medium) {
            Image(systemName: "checkmark.circle")
                .font(.system(size: ConstructTheme.TextSize.section))
                .foregroundColor(ConstructTheme.design(.successText))
                .accessibilityHidden(true)
            Text("Thank you. Your feedback was sent.")
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.foreground))
                .accessibilityIdentifier("feedback-sent")
        }
        .frame(maxWidth: .infinity)
        .padding(.top, ConstructTheme.Space.large)
    }

    private func screenshot(_ data: Data) -> some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            SectionLabel("Screenshot")
            DesignCard {
                if let image = UIImage(data: data) {
                    Image(uiImage: image)
                        .resizable()
                        .scaledToFit()
                        .frame(maxHeight: ConstructTheme.ControlSize.feedbackPreview)
                        .frame(maxWidth: .infinity)
                        .padding(ConstructTheme.Space.medium)
                        .accessibilityLabel("Screenshot of the screen")
                }
                HStack(spacing: ConstructTheme.Space.medium) {
                    Button("Mark up") { beginMarkup(data) }
                        .accessibilityIdentifier("feedback-markup")
                    Spacer()
                    Button("Remove", role: .destructive, action: model.removeScreenshot)
                        .accessibilityIdentifier("feedback-remove-screenshot")
                }
                .padding(ConstructTheme.Space.medium)
            }
        }
    }

    private func choice(_ title: String, _ icon: String, _ like: Bool) -> some View {
        let chosen = model.liked == like
        return Button { model.choose(like) } label: {
            Label(title, systemImage: chosen ? icon + ".fill" : icon)
                .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch)
        }
        .buttonStyle(.bordered)
        .tint(chosen ? ConstructTheme.color(.primary) : ConstructTheme.color(.mutedForeground))
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .accessibilityIdentifier(like ? "feedback-like" : "feedback-dislike")
    }

    private func beginMarkup(_ data: Data) {
        let file = FileManager.default.temporaryDirectory
            .appendingPathComponent("feedback-\(UUID().uuidString).png")
        guard (try? data.write(to: file)) != nil else { return }
        markup = MarkupFile(file: file)
    }

    /// What the person drew replaces the screenshot; the temporary file goes either way.
    private func readMarkup() {
        guard let file = markup?.file else { return }
        if let marked = try? Data(contentsOf: file) { model.replaceScreenshot(marked) }
        try? FileManager.default.removeItem(at: file)
        markup = nil
    }
}

/// The temporary file the Markup works on, so the cover can be presented for it.
private struct MarkupFile: Identifiable {
    let file: URL
    var id: URL { file }
}
