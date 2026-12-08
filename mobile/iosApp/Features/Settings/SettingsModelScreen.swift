import ConstructShared
import SwiftUI

/// The model page: the address, the name and the key of the language model, with Save, Test and Remove key.
struct SettingsModelPage: View {
    @ObservedObject var state: FlowState<SettingsState>
    let actions: SettingsActions
    @FocusState private var focus: SettingsField?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                SectionNote("The language model Construct uses to answer and to learn from your tools.")
                DesignCard {
                    form.padding(ConstructTheme.Space.large)
                }
            }
            .padding(ConstructTheme.Space.large)
        }
        .scrollDismissesKeyboard(.interactively)
        .background(ConstructTheme.color(.background))
        .navigationTitle("Model")
        .navigationBarTitleDisplayMode(.inline)
    }

    private var form: some View {
        let current = state.value
        return VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
            field("Address", .address, missing: current.addressMissing) {
                TextField("https://", text: binding(.address, \.address))
                    .keyboardType(.URL)
            }
            field("Model name", .modelName, missing: current.modelMissing) {
                TextField("Model name", text: binding(.modelName, \.model))
            }
            field("API key", .key) {
                SecureField(current.keyIsSet ? "••••••••" : "API key", text: binding(.key, \.keyEntry))
            }
            if current.keyIsSet {
                Text("A key is saved. Leave this empty to keep it.")
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundStyle(ConstructTheme.color(.mutedForeground))
            }
            InlineNotice(text: current.keyNote)
            buttons(current)
            if current.saved {
                InlineNotice(text: "Saved.", icon: "NoticeCheck")
            }
            if let failure = current.failure {
                InlineNotice(text: failure, error: true)
            }
            if let check = current.check as? SettingsCheckShown {
                SettingsChecks(check: check)
            }
        }
        .foregroundStyle(ConstructTheme.color(.foreground))
    }

    private func field<Input: View>(
        _ title: String,
        _ field: SettingsField,
        missing: Bool = false,
        @ViewBuilder input: () -> Input
    ) -> some View {
        let border = missing ? ColorRole.destructive : focus == field ? .ring : .input
        let shape = RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
        return VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            Text(title)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
                .foregroundStyle(ConstructTheme.color(missing ? .dangerForeground : .foreground))
                .accessibilityHidden(true)
            input()
                .accessibilityLabel(title)
                .focused($focus, equals: field)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .onSubmit { focus = nil }
                .padding(.horizontal, ConstructTheme.Space.medium)
                .frame(minHeight: ConstructTheme.ControlSize.touch)
                .background(ConstructTheme.color(.card), in: shape)
                .overlay {
                    let stroke = focus == field
                        ? ConstructTheme.ControlSize.focusStroke : ConstructTheme.ControlSize.stroke
                    shape.strokeBorder(ConstructTheme.color(border), lineWidth: stroke)
                }
            if missing {
                Text("This field is required")
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundStyle(ConstructTheme.color(.dangerForeground))
            }
        }
    }

    private func binding(_ field: SettingsField, _ keyPath: KeyPath<SettingsState, String>) -> Binding<String> {
        Binding(get: { state.value[keyPath: keyPath] }, set: { actions.edit(field, $0) })
    }

    /// Test and Save side by side, and under them, when a key is saved, Remove key as a red link.
    private func buttons(_ current: SettingsState) -> some View {
        VStack(spacing: ConstructTheme.Space.small) {
            HStack(spacing: ConstructTheme.Space.small) {
                Button {
                    run(actions.test)
                } label: {
                    HStack {
                        if current.testing { ProgressView().controlSize(.small).accessibilityHidden(true) }
                        Text("Test")
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(SettingsButton(fill: .card, ink: .foreground, outlined: true))
                .disabled(!current.canTest)
                Button {
                    run(actions.save)
                } label: {
                    Text("Save").frame(maxWidth: .infinity)
                }
                .buttonStyle(SettingsButton(fill: .primary, ink: .primaryForeground))
            }
            if current.keyIsSet {
                Button("Remove key", role: .destructive) { run(actions.remove) }
                    .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
                    .foregroundStyle(ConstructTheme.color(.dangerForeground))
                    .frame(minHeight: ConstructTheme.ControlSize.touch)
            }
        }
        .frame(maxWidth: .infinity)
    }

    private func run(_ action: () -> Void) {
        focus = nil
        action()
    }
}

private struct SettingsButton: ButtonStyle {
    let fill: ColorRole
    let ink: ColorRole
    var outlined = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
            .padding(.horizontal, ConstructTheme.Space.large)
            .frame(minHeight: ConstructTheme.ControlSize.touch)
            .foregroundStyle(ConstructTheme.color(ink))
            .background(ConstructTheme.color(fill), in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
            .overlay {
                if outlined {
                    RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
                        .strokeBorder(ConstructTheme.color(.input), lineWidth: ConstructTheme.ControlSize.stroke)
                }
            }
            .opacity(configuration.isPressed || !enabled ? 0.55 : 1)
    }
}

private struct SettingsChecks: View {
    let check: SettingsCheckShown

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            Text("Checks of the model")
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
            line("Answers", check.answers)
            line("Uses tools", check.tools)
        }
    }

    @ViewBuilder
    private func line(_ title: String, _ line: CheckLine) -> some View {
        switch line.status {
        case .checking:
            HStack(spacing: ConstructTheme.Space.small) {
                ProgressView().controlSize(.small).accessibilityHidden(true)
                Text("\(title): checking")
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundStyle(ConstructTheme.color(.mutedForeground))
            }
        case .works:
            InlineNotice(text: "\(title): works", icon: "NoticeCheck")
        case .failed:
            InlineNotice(text: "\(title): \(line.reason ?? "failed")", error: true)
        case .skipped:
            InlineNotice(text: "\(title): skipped", icon: "NoticeCircle")
        }
    }
}
