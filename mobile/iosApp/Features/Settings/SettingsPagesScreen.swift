import ConstructShared
import SwiftUI

/// The Appearance page: as the phone is, always light or always dark.
struct SettingsAppearancePage: View {
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system

    var body: some View {
        ScrollView {
            DesignCard {
                ForEach(Array(Appearance.allCases.enumerated()), id: \.element) { index, choice in
                    if index > 0 { RowDivider() }
                    Button { appearance = choice } label: {
                        DesignRow(
                            title: choice.title,
                            sub: choice == .system ? "Match your phone" : nil,
                            lead: { EmptyView() },
                            trail: {
                                if appearance == choice {
                                    Image(systemName: "checkmark")
                                        .foregroundColor(ConstructTheme.design(.primaryText))
                                }
                            }
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(appearance == choice ? .isSelected : [])
                    .accessibilityIdentifier("appearance-\(choice.rawValue)")
                }
            }
            .padding(ConstructTheme.Space.large)
        }
        .background(ConstructTheme.color(.background))
        .navigationTitle("Appearance")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// The Dashboard page: what the computer's setup does, and how far it is.
struct SettingsSetupPage: View {
    let extras: SettingsExtras
    let state: SettingsState

    var body: some View {
        let setup = extras.setup
        ScrollView {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                SectionNote(
                    "Construct reads your recent coding sessions and builds your dashboard: your trackers, your "
                        + "projects and the time you spent on them. The computer runs it."
                )
                if !state.keyIsSet || state.model.isEmpty {
                    DesignAlert(text: "No model is set, so the dashboard cannot be built. Set the model first.",
                                tone: .warning)
                }
                if !extras.collecting {
                    DesignAlert(text: "Collection is off, so there is nothing to read.", tone: .warning)
                }
                DesignCard {
                    Text("The last 14 days hold \(setup.sessions) sessions with activity.")
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .padding(ConstructTheme.Space.large)
                    RowDivider()
                    step("Writing the session files", setup.built)
                    RowDivider()
                    step("Reading the sessions and building the dashboard", setup.built)
                }
                if setup.built {
                    DesignAlert(text: "The dashboard is built. What was found: \(setup.found)", tone: .success)
                }
            }
            .padding(ConstructTheme.Space.large)
        }
        .background(ConstructTheme.color(.background))
        .navigationTitle("Dashboard")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func step(_ title: String, _ done: Bool) -> some View {
        DesignRow(
            title: title,
            lead: { EmptyView() },
            trail: { DesignBadge(text: done ? "done" : "waiting", tone: done ? .success : .outline) }
        )
    }
}

/// The Collection page: whether the computer collects from the coding tools, the privacy check and each tool.
struct SettingsCollectionPage: View {
    let extras: SettingsExtras
    @State private var query = ""

    private var wanted: String { query.trimmingCharacters(in: .whitespaces).lowercased() }

    private func matches(_ group: ConnectorGroup) -> [ConnectorTool] {
        group.tools.filter {
            wanted.isEmpty || [$0.name, group.title, $0.reads].joined(separator: " ").lowercased().contains(wanted)
        }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                DesignCard {
                    DesignRow(
                        title: "Collect from my coding tools",
                        sub: "When this is off the agent stores nothing. What is written meanwhile is never collected.",
                        lead: { EmptyView() },
                        trail: { DesignBadge(text: extras.collecting ? "On" : "Off",
                                             tone: extras.collecting ? .success : .neutral, dot: true) }
                    )
                }
                PrivacyCheckCard(items: SettingsExtrasKt.privacyCheck(groups: extras.groups))
                TextField("Search connectors", text: $query)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .padding(.horizontal, ConstructTheme.Space.medium)
                    .frame(minHeight: ConstructTheme.ControlSize.touch)
                    .background(ConstructTheme.color(.card),
                                in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
                    .overlay(RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
                        .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke))
                ForEach(extras.groups, id: \.title) { group in
                    let tools = matches(group)
                    if !tools.isEmpty {
                        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                            SectionLabel(group.title)
                            DesignCard {
                                ForEach(Array(tools.enumerated()), id: \.offset) { index, tool in
                                    if index > 0 { RowDivider() }
                                    ToolRow(tool: tool, collecting: extras.collecting)
                                }
                            }
                        }
                    }
                }
                SectionNote("Construct never sends anything without asking unless a tool says \"Without asking\".")
            }
            .padding(ConstructTheme.Space.large)
        }
        .background(ConstructTheme.color(.background))
        .navigationTitle("Collection")
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct PrivacyCheckCard: View {
    let items: [PrivacyItem]

    var body: some View {
        let review = items.filter { $0.tone == .warning }.count
        TitledCard(
            title: "Privacy check",
            action: {
                DesignBadge(text: review > 0 ? "\(review) \(review == 1 ? "thing" : "things") to review" : "All good",
                            tone: review > 0 ? .warning : .success, dot: true)
            },
            content: {
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    if index > 0 { RowDivider() }
                    HStack(alignment: .top, spacing: ConstructTheme.Space.medium) {
                        DesignBadge(text: label(item.tone), tone: tone(item.tone))
                        Text(item.text)
                            .font(.system(size: ConstructTheme.TextSize.secondary))
                            .foregroundColor(ConstructTheme.color(.foreground))
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .padding(ConstructTheme.Space.large)
                    .accessibilityElement(children: .combine)
                }
            }
        )
    }

    private func label(_ tone: PrivacyTone) -> String {
        switch tone {
        case .warning: "Review"
        case .info: "Note"
        case .success: "OK"
        }
    }

    private func tone(_ tone: PrivacyTone) -> DesignTone {
        switch tone {
        case .warning: .warning
        case .info: .info
        case .success: .success
        }
    }
}

private struct ToolRow: View {
    let tool: ConnectorTool
    let collecting: Bool

    private var state: (String, DesignTone) {
        if !tool.connected { return ("Not connected", .outline) }
        return tool.on && collecting ? ("On", .success) : ("Paused", .warning)
    }

    private var acts: String {
        tool.acts.isEmpty
            ? "Nothing. Construct only reads"
            : tool.acts.map { "\($0.text) (\($0.asksFirst ? "asks you first" : "without asking"))" }
                .joined(separator: "; ")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            HStack {
                Text(tool.name)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                Spacer()
                DesignBadge(text: state.0, tone: state.1, dot: tool.connected)
            }
            line(tool.connected ? "Reads" : "Will read", tool.reads)
            line(tool.connected ? "Acts" : "Will act", acts)
            if !tool.cant.isEmpty { line(tool.connected ? "Can't" : "Won't", tool.cant) }
        }
        .padding(ConstructTheme.Space.large)
        .accessibilityElement(children: .combine)
    }

    private func line(_ name: String, _ value: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.small) {
            Text(name)
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .frame(minWidth: ConstructTheme.ControlSize.touch, alignment: .leading)
            Text(value)
                .foregroundColor(ConstructTheme.color(.foreground))
        }
        .font(.system(size: ConstructTheme.TextSize.secondary))
    }
}
