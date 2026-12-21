import SwiftUI

/// The feedback window, drawn as the desktop one is: a card with its title and a close button, a like and a dislike,
/// the text, the screenshot taken when it opened (edited in place, removed or added back), whether the person may be
/// contacted and at which email, a line with what else is sent, and Cancel and Send at the bottom. Editing the
/// screenshot takes the whole window until Cancel or Done. Closing it unsent keeps what was written for next time.
struct FeedbackScreen: View {
    @ObservedObject var model: FeedbackDraft
    let close: () -> Void
    @State private var editing = false
    @FocusState private var typing: Bool

    var body: some View {
        Group {
            if editing, let original = model.original {
                ScreenshotEditor(screenshot: original, marks: model.marks) { marks in
                    if let marks { model.mark(marks) }
                    editing = false
                }
            } else {
                window
            }
        }
        .background(ConstructTheme.color(.card).ignoresSafeArea())
        .interactiveDismissDisabled(model.sending || editing)
        .onDisappear { model.closed() }
    }

    private var window: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            header
            ScrollView {
                VStack(alignment: .leading, spacing: FeedbackLayout.gap) {
                    switch model.phase {
                    case .sent: sent
                    default: form
                    }
                }
                .padding(FeedbackLayout.padding)
            }
            .scrollDismissesKeyboard(.interactively)
            footer
        }
    }

    private var header: some View {
        HStack {
            Text("Send feedback")
                .font(.system(size: ConstructTheme.TextSize.lead, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .accessibilityAddTraits(.isHeader)
            Spacer()
            FeedbackIconButton(icon: "xmark", label: "Close", action: close)
                .disabled(model.sending)
                .accessibilityIdentifier("feedback-close")
        }
        .padding(.horizontal, FeedbackLayout.padding)
        .padding(.top, FeedbackLayout.padding)
    }

    private var form: some View {
        VStack(alignment: .leading, spacing: FeedbackLayout.gap) {
            rating
            textField
            screenshotRow
            contactSection
            HStack(spacing: ConstructTheme.Space.extraSmall) {
                Image(systemName: "info.circle").accessibilityHidden(true)
                Text(model.context.alsoSends)
            }
            .font(.system(size: ConstructTheme.TextSize.caption))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("feedback-also-sends")
            if case let .failed(reason) = model.phase {
                InlineNotice(text: "The feedback was not sent: \(reason)", error: true)
            }
        }
    }

    private var rating: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: FeedbackLayout.gap) {
                ratingQuestion
                Spacer(minLength: 0)
                ratingButtons(fill: false)
            }
            // On a phone the question takes the row, so the two buttons share the row under it.
            VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                ratingQuestion
                ratingButtons(fill: true)
            }
        }
    }

    private var ratingQuestion: some View {
        Text("How is Construct working for you?")
            .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
            .foregroundColor(ConstructTheme.color(.foreground))
    }

    private func ratingButtons(fill: Bool) -> some View {
        HStack(spacing: ConstructTheme.Space.small) {
            choice("Like", "hand.thumbsup", true, fill: fill)
            choice("Dislike", "hand.thumbsdown", false, fill: fill)
        }
    }

    private var textField: some View {
        TextField("What works, what\u{2019}s broken, what you\u{2019}d like to have\u{2026}", text: $model.text,
                  axis: .vertical)
            .lineLimit(5...10)
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .focused($typing)
            .padding(ConstructTheme.Space.medium)
            .frame(minHeight: FeedbackLayout.textHeight, alignment: .topLeading)
            .background(ConstructTheme.color(.background))
            .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.small))
            .overlay(FeedbackOutline())
            .accessibilityLabel("Your feedback")
            .accessibilityIdentifier("feedback-text")
    }

    private var sent: some View {
        VStack(spacing: ConstructTheme.Space.small) {
            Image(systemName: "checkmark.circle")
                .font(.system(size: ConstructTheme.TextSize.section))
                .foregroundColor(ConstructTheme.design(.successText))
                .accessibilityHidden(true)
            Text("Thanks, it\u{2019}s sent")
                .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
            Text(sentText)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .multilineTextAlignment(.center)
                .accessibilityIdentifier("feedback-sent")
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, ConstructTheme.Space.large)
    }

    private var sentText: String {
        let email = model.email.trimmingCharacters(in: .whitespacesAndNewlines)
        return "The Construct team got your feedback" + (model.attached ? ", with your screenshot." : ".")
            + (model.contact ? " They may write to you at \(email)." : "")
    }

    private var footer: some View {
        HStack(spacing: ConstructTheme.Space.small) {
            Spacer()
            if model.phase == .sent {
                Button("Done", action: close)
                    .buttonStyle(FeedbackButtonStyle(kind: .primary))
                    .accessibilityIdentifier("feedback-done")
            } else {
                Button("Cancel", action: close)
                    .buttonStyle(FeedbackButtonStyle(kind: .ghost))
                    .disabled(model.sending)
                    .accessibilityIdentifier("feedback-cancel")
                Button {
                    typing = false
                    Task { await model.send() }
                } label: {
                    HStack(spacing: ConstructTheme.Space.extraSmall) {
                        if model.sending {
                            Text("Sending\u{2026}")
                        } else {
                            Image(systemName: "paperplane").accessibilityHidden(true)
                            Text("Send")
                        }
                    }
                }
                .buttonStyle(FeedbackButtonStyle(kind: .primary))
                .disabled(!model.canSend)
                .accessibilityIdentifier("feedback-send")
            }
        }
        .padding(FeedbackLayout.padding)
        .overlay(alignment: .top) { FeedbackRule() }
    }
}

/// The screenshot row, the contact section and the like and dislike buttons of the window.
extension FeedbackScreen {
    @ViewBuilder var screenshotRow: some View {
        if model.attached, let preview = model.preview {
            HStack(spacing: FeedbackLayout.gap) {
                Button { editing = true } label: {
                    Image(uiImage: preview)
                        .resizable()
                        .scaledToFit()
                        .frame(width: FeedbackLayout.thumbnail, height: FeedbackLayout.thumbnail)
                        .overlay(Rectangle().stroke(ConstructTheme.color(.border),
                                                    lineWidth: ConstructTheme.ControlSize.stroke))
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Edit the screenshot")
                .accessibilityIdentifier("feedback-thumbnail")
                VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                    Text("Screenshot of \(model.context.page)")
                        .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
                        .foregroundColor(ConstructTheme.color(.foreground))
                    Text(model.marks.summary)
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .accessibilityIdentifier("feedback-screenshot-summary")
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                FeedbackIconButton(icon: "pencil", label: "Edit the screenshot") { editing = true }
                    .accessibilityIdentifier("feedback-markup")
                FeedbackIconButton(icon: "trash", label: "Delete the screenshot", action: model.removeScreenshot)
                    .accessibilityIdentifier("feedback-remove-screenshot")
            }
            .padding(ConstructTheme.Space.small)
            .overlay(FeedbackOutline(radius: ConstructTheme.Radius.medium))
        } else if model.original != nil {
            HStack(spacing: FeedbackLayout.gap) {
                Image(systemName: "photo")
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .accessibilityHidden(true)
                Text("No screenshot")
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button("Add screenshot", action: model.addScreenshot)
                    .buttonStyle(FeedbackButtonStyle(kind: .ghost))
                    .accessibilityIdentifier("feedback-add-screenshot")
            }
            .padding(ConstructTheme.Space.small)
            .overlay(FeedbackOutline(radius: ConstructTheme.Radius.medium, dashed: true))
        }
    }

    var contactSection: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            Button { model.contact.toggle() } label: {
                HStack(spacing: ConstructTheme.Space.small) {
                    FeedbackCheckbox(isOn: model.contact)
                    Text("You may contact me about this")
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.foreground))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(model.contact ? [.isSelected] : [])
            .accessibilityIdentifier("feedback-contact")
            if model.contact {
                VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                    TextField("name@company.com", text: $model.email)
                        .keyboardType(.emailAddress)
                        .textContentType(.emailAddress)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .focused($typing)
                        .padding(.horizontal, ConstructTheme.Space.medium)
                        .frame(height: FeedbackLayout.control)
                        .background(ConstructTheme.color(.background))
                        .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.small))
                        .overlay(FeedbackOutline(error: !model.email.isEmpty && !model.emailIsAddress))
                        .accessibilityLabel("Email to contact you")
                        .accessibilityIdentifier("feedback-email")
                    if !model.email.isEmpty && !model.emailIsAddress {
                        Text("Enter a valid email, for example name@company.com.")
                            .font(.system(size: ConstructTheme.TextSize.caption))
                            .foregroundColor(ConstructTheme.color(.destructive))
                            .accessibilityIdentifier("feedback-email-error")
                    }
                }
                .padding(.leading, FeedbackLayout.indent)
            }
        }
    }

    func choice(_ title: String, _ icon: String, _ like: Bool, fill: Bool) -> some View {
        let chosen = model.liked == like
        return Button { model.choose(like) } label: {
            HStack(spacing: ConstructTheme.Space.extraSmall) {
                Image(systemName: chosen ? icon + ".fill" : icon).accessibilityHidden(true)
                Text(title)
            }
            .frame(maxWidth: fill ? .infinity : nil)
        }
        .buttonStyle(FeedbackButtonStyle(kind: .outline, pressed: chosen))
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .accessibilityIdentifier(like ? "feedback-like" : "feedback-dislike")
    }
}
