import ConstructShared
import SwiftUI
import UIKit

/// What the sync tells a page: the notice, the time the copy was last brought up to date, and what "Try again" does.
struct SyncNoticeContent {
    let notice: SyncNotice
    let lastSynced: Date?
    let tryAgain: () -> Void
}

private struct SyncNoticeKey: EnvironmentKey {
    static let defaultValue: SyncNoticeContent? = nil
}

extension EnvironmentValues {
    /// Set by the frame for every page that has something to sync, and read by that page's row and label. A page
    /// without it (the Glasshouse page, a page one step down) shows no notice.
    var syncNotice: SyncNoticeContent? {
        get { self[SyncNoticeKey.self] }
        set { self[SyncNoticeKey.self] = newValue }
    }
}

enum SyncText {
    static let syncing = "Syncing with your computer."
    static let justSynced = "Up to date. Synced just now."

    static func notReachable(lastSynced: Date?) -> String {
        guard let lastSynced else { return "The computer is not reachable." }
        return "The computer is not reachable. Last sync \(lastSynced.formatted(date: .abbreviated, time: .shortened))."
            + " The copy on this phone is shown."
    }

    /// The time of the last sync as the Computer page words it.
    static func lastSync(_ date: Date) -> String {
        "Last sync \(date.formatted(date: .abbreviated, time: .shortened))"
    }

    /// The saved time (RFC 3339), or nil when the copy was never brought up to date.
    static func date(_ saved: String?) -> Date? {
        guard let saved else { return nil }
        return (try? Date.ISO8601FormatStyle(includingFractionalSeconds: true).parse(saved))
            ?? (try? Date.ISO8601FormatStyle().parse(saved))
    }
}

/// "The computer is not reachable" with "Try again". It is the first row of the page's list, so it scrolls away with
/// the page, and it stays until a sync works. It draws nothing for any other notice: see `SyncNoticeLabel`.
struct SyncNoticeRow: View {
    @Environment(\.syncNotice) private var content

    var body: some View {
        if let content, content.notice == .notReachable {
            InlineNotice(
                text: SyncText.notReachable(lastSynced: content.lastSynced),
                icon: "NoticeMonitorOff",
                actions: [.init(title: "Try again", run: content.tryAgain)]
            )
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.vertical, ConstructTheme.Space.medium)
        }
    }
}

/// "Syncing with your computer." and "Up to date. Synced just now.", which come and go by themselves: a small label
/// over the top of the page. It takes no room, so nothing moves under a finger, and a touch goes through it.
private struct SyncNoticeLabel: View {
    @Environment(\.syncNotice) private var content

    var body: some View {
        Group {
            switch content?.notice {
            case .syncing: label(SyncText.syncing) { ProgressView().controlSize(.mini).accessibilityHidden(true) }
            case .justSynced: label(SyncText.justSynced) { FeatureIcon("NoticeCheck", size: iconSize) }
            default: EmptyView()
            }
        }
        .allowsHitTesting(false)
    }

    private let iconSize = ConstructTheme.ControlSize.smallIcon

    private func label(_ text: String, @ViewBuilder icon: () -> some View) -> some View {
        HStack(spacing: ConstructTheme.Space.small) {
            icon().frame(width: iconSize, height: iconSize)
            Text(text).font(.system(size: ConstructTheme.TextSize.secondary))
        }
        .foregroundStyle(ConstructTheme.color(.mutedForeground))
        .padding(.horizontal, ConstructTheme.Space.medium)
        .padding(.vertical, ConstructTheme.Space.small)
        .background(ConstructTheme.color(.card), in: Capsule())
        .overlay {
            Capsule().strokeBorder(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
        }
        .padding(ConstructTheme.Space.small)
    }
}

extension View {
    /// Puts the notices that come and go over the top of this page. A page with a `SyncNoticeRow` has it too.
    func syncNoticeLabel() -> some View {
        overlay(alignment: .top) { SyncNoticeLabel() }
    }
}

/// A page that is not a list: the notice above the page's own content.
struct SyncNoticePage<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            content.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .syncNoticeLabel()
    }
}

enum SyncAnnouncement {
    /// "Up to date. Synced just now." is read out once, after what VoiceOver is saying; the others are not.
    static func post(_ notice: SyncNotice) {
        guard notice == .justSynced else { return }
        UIAccessibility.post(notification: .announcement, argument: SyncText.justSynced)
    }
}
