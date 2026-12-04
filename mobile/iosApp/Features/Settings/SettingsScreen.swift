import ConstructShared
import SwiftUI

struct SettingsActions {
    let edit: (SettingsField, String) -> Void
    let save: () -> Void
    let test: () -> Void
    let remove: () -> Void
    let reload: () -> Void
}

/// The Settings list: the Construct group (collection, model, dashboard setup, the computer) and the App group
/// (appearance), each row a page one step down. `extras` holds what no copy holds yet; without it the collection and
/// dashboard rows are hidden.
struct SettingsScreen<Computer: View>: View {
    @ObservedObject var state: FlowState<SettingsState>
    let actions: SettingsActions
    let status: ComputerStatus
    let extras: SettingsExtras?
    let computer: Computer
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system

    var body: some View {
        Group {
            if state.value.loading {
                SyncNoticePage { ProgressView("Loading the settings") }
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                        SyncNoticeRow()
                        VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                            if let reason = state.value.unavailable {
                                InlineNotice(
                                    text: "The settings are not available: \(reason)",
                                    error: true,
                                    actions: [.init(title: "Try again", run: actions.reload)]
                                )
                            }
                            construct
                            app
                        }
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.bottom, ConstructTheme.Space.large)
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ConstructTheme.color(.background))
    }

    private var construct: some View {
        let current = state.value
        return VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            SectionLabel("Construct")
            DesignCard {
                if let extras {
                    NavigationLink { SettingsCollectionPage(extras: extras) } label: {
                        row("Collection", "What Construct reads in your tools", .primaryText, "tray.full",
                            trail: "\(extras.liveTools) of \(extras.tools.count)")
                    }
                    .accessibilityIdentifier("open-collection")
                    RowDivider(inset: ConstructTheme.ControlSize.touch + ConstructTheme.Space.large)
                }
                if current.unavailable == nil {
                    NavigationLink { SettingsModelPage(state: state, actions: actions) } label: {
                        row("Model", current.keyIsSet && !current.model.isEmpty ? current.model : "No model set",
                            .catPurple, "sparkles")
                    }
                    .accessibilityIdentifier("open-model")
                    RowDivider(inset: ConstructTheme.ControlSize.touch + ConstructTheme.Space.large)
                }
                if let extras {
                    NavigationLink { SettingsSetupPage(extras: extras, state: state.value) } label: {
                        row("Dashboard", "Build your trackers and projects from your sessions", .catTeal,
                            "square.grid.2x2", badge: extras.setup.built ? "Built" : nil)
                    }
                    .accessibilityIdentifier("open-setup")
                    RowDivider(inset: ConstructTheme.ControlSize.touch + ConstructTheme.Space.large)
                }
                NavigationLink {
                    computer
                } label: {
                    ComputerSettingsRow(status: status)
                }
                .accessibilityIdentifier("open-computer")
            }
            .buttonStyle(.plain)
        }
    }

    private var app: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            SectionLabel("App")
            DesignCard {
                NavigationLink { SettingsAppearancePage() } label: {
                    row("Appearance", nil, .catBrown, "circle.lefthalf.filled", trail: appearance.title)
                }
                .accessibilityIdentifier("open-appearance")
            }
            .buttonStyle(.plain)
        }
    }

    private func row(_ title: String, _ sub: String?, _ tint: DesignColor, _ icon: String, trail: String? = nil,
                     badge: String? = nil) -> some View {
        DesignRow(
            title: title,
            sub: sub,
            lead: { DesignTile(icon: icon, tint: tint, solid: true) },
            trail: {
                if let badge { DesignBadge(text: badge, tone: .success, dot: true) }
                if let trail { TrailText(trail) }
                RowChevron()
            }
        )
    }
}
