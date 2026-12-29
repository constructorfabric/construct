import ConstructShared
import SwiftUI

struct SettingsActions {
    /// What a field of the model holds now. A field reads it here and not from the state the page drew last, which
    /// comes a moment later: with that one a letter typed in between is lost.
    let text: (SettingsField) -> String
    let edit: (SettingsField, String) -> Void
    let save: () -> Void
    let test: () -> Void
    let remove: () -> Void
    let reload: () -> Void
}

/// The Settings list: the Construct group (collection, model, dashboard setup, the status of the computer's agent), the
/// App group (appearance), each row a page one step down, the Help group (feedback, the sheet a shake opens), and under
/// them a line with the app's version and whether the computer answers. `extras` holds what no copy holds yet; without
/// it the collection and dashboard rows are hidden. The app does not know the person's name, so the list has no profile
/// card.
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
                            help
                            footer
                        }
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.bottom, ConstructTheme.Space.large)
                    }
                }
                .syncNoticeLabel()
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
                    StatusSettingsRow(status: status)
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

    private var help: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            SectionLabel("Help")
            DesignCard {
                Button {
                    NotificationCenter.default.post(name: .constructFeedbackAsked, object: nil)
                } label: {
                    row("Send feedback", "Tell us what works and what doesn’t", .catTeal, "bubble.left")
                }
                .accessibilityIdentifier("open-feedback")
            }
            .buttonStyle(.plain)
        }
    }

    /// The app's version and build, and that the computer answers when it does.
    private var footer: some View {
        Text(Self.footerText(connected: status.connected))
            .font(.system(size: ConstructTheme.TextSize.caption))
            .foregroundStyle(ConstructTheme.color(.mutedForeground))
            .multilineTextAlignment(.center)
            .frame(maxWidth: .infinity)
            .padding(.vertical, ConstructTheme.Space.extraSmall)
            .accessibilityIdentifier("settings-footer")
    }

    static func footerText(connected: Bool, version: String = Self.appVersion) -> String {
        "Construct \(version)" + (connected ? " · Connected to your computer" : "")
    }

    private static var appVersion: String {
        let info = Bundle.main.infoDictionary
        let version = info?["CFBundleShortVersionString"] as? String ?? ""
        let build = info?["CFBundleVersion"] as? String ?? ""
        return build.isEmpty ? version : "\(version) (\(build))"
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
