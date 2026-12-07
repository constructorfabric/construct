/// The five pages of the app, in the order of the tab bar. The icons are Lucide 1.33.0 (ISC licence),
/// in the asset catalog; the tab bar tints them.
enum Page: CaseIterable, Identifiable {
    case chat
    case glasshouse
    case tracker
    case memory
    case settings

    var id: Self { self }

    var title: String {
        switch self {
        case .chat: "Chat"
        case .memory: "Memory"
        case .tracker: "Tracker"
        case .glasshouse: "Glasshouse"
        case .settings: "Settings"
        }
    }

    /// Whether the page's first screen has actions of its own. Only a screen with actions, or with a way back, has a
    /// bar: the chat has its history button and its New chat button, and no other first screen has anything to put
    /// in one.
    var hasActions: Bool { self == .chat }

    /// Whether the sync's notice shows at the top of the page. The Glasshouse page has nothing to sync: its address
    /// bar is the top of the page.
    var showsSyncNotice: Bool { self != .glasshouse }

    /// The name of the page's icon in the asset catalog.
    var icon: String {
        switch self {
        case .chat: "PageChat"
        case .memory: "PageMemory"
        case .tracker: "PageDashboard"
        case .glasshouse: "PageGlasshouse"
        case .settings: "PageSettings"
        }
    }
}
