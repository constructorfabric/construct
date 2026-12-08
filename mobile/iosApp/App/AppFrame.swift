import SwiftUI

/// The frame every page sits in: the tab bar, and for each page a navigation stack. No screen shows a title: the tab
/// bar says where the person is. A screen has a bar only when it has a way back or actions, so the first screen of a
/// page has none unless the page has actions. The title is still there for VoiceOver, as a heading. `content` draws
/// one page. A page that has something to sync gets the sync's notice in its environment, and
/// shows it as the first thing of its content; nothing shows while all is fine. A tab with a count in `badges` shows
/// it, as the Memory tab counts what is overdue; a count of 0 shows nothing.
struct AppFrame<Content: View>: View {
    let syncNotice: SyncNoticeContent
    @Binding var selected: Page
    var badges: [Page: Int] = [:]
    @ViewBuilder let content: (Page) -> Content

    var body: some View {
        TabView(selection: $selected) {
            ForEach(Page.allCases) { page in
                NavigationStack {
                    content(page)
                        .environment(\.syncNotice, page.showsSyncNotice ? syncNotice : nil)
                        .navigationTitle(page.title)
                        .navigationBarTitleDisplayMode(.inline)
                        .toolbar(page.hasActions ? .automatic : .hidden, for: .navigationBar)
                        .modifier(PageHeading(title: page.title, shown: !page.hasActions))
                }
                .tabItem { Label(page.title, image: page.icon) }
                .badge(badges[page] ?? 0)
                .tag(page)
            }
        }
        .tint(ConstructTheme.color(.linkForeground))
    }
}

/// The title of a page that has no bar, kept for VoiceOver as a heading at the top of the page: nothing is drawn and
/// a touch goes through it.
private struct PageHeading: ViewModifier {
    let title: String
    let shown: Bool

    func body(content: Content) -> some View {
        content.overlay(alignment: .topLeading) {
            if shown {
                Color.clear
                    .frame(width: 1, height: 1)
                    .allowsHitTesting(false)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(title)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("page-title-\(title)")
            }
        }
    }
}
