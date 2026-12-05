import ConstructShared

/// The parts of the design that neither the phone nor the computer holds yet: the Plan's goals and tasks, a ticket's
/// details, the time per app, chat and website, and the computer's collection and dashboard setup. Debug builds fill
/// them with sample data so the pages can be seen; release builds have none and the pages hide those parts, as on
/// Android.
enum DesignExtras {
    static var tracker: TrackerExtras? {
        #if DEBUG
        return SampleData.tracker
        #else
        return nil
        #endif
    }

    static var settings: SettingsExtras? {
        #if DEBUG
        return SampleData.settings
        #else
        return nil
        #endif
    }
}

#if DEBUG
/// The sample data of debug builds: the same as Android's debug source set.
private enum SampleData {
    static let tracker = TrackerExtras(plan: plan, tickets: tickets, unread: unread)
    static let settings = SettingsExtras(collecting: true, groups: groups, setup: setup)

    private static let plan = PlanState(
        dayGoals: [PlanGoal(text: "Ship the release notes", percent: 70),
                   PlanGoal(text: "Review the open pull requests", percent: 35)],
        weekGoals: [PlanGoal(text: "Release 1.0 is out", percent: 55),
                    PlanGoal(text: "Onboarding survey is analysed", percent: 20)],
        dayTasks: [
            task("Plan the release", "Atlas", "Today 15:00", .do),
            task("Reply to the partner", "Atlas", "Overdue · was Mon", .do, overdue: true),
            task("Size the market", "Harbor", "Tomorrow", .schedule),
            task("Book the offsite", "Harbor", "This week", .delegate),
            task("Tidy the old board", "Atlas", "Someday", .drop, done: true)
        ],
        weekTasks: [
            task("Finish the pricing page", "Atlas", "Thu 14:00", .do),
            task("Interview two customers", "Harbor", "Fri", .schedule)
        ]
    )

    private static func task(_ title: String, _ project: String, _ when: String, _ place: Quadrant,
                             done: Bool = false, overdue: Bool = false) -> PlanTask {
        PlanTask(title: title, project: project, whenText: when, quadrant: place, done: done, overdue: overdue)
    }

    private static let tickets: [String: TicketDetails] = [
        "ATL-1": TicketDetails(
            id: "ATL-1", title: "Plan the release", project: "Atlas", priority: "Major", type: "Task",
            state: "In progress", assignee: "You", subsystem: "Release", fixVersions: "1.0", estimation: "2d",
            spent: "1 h 35 min", reporter: "Maria Lopez", created: "6 days ago", updated: "yesterday",
            tags: ["release", "planning"],
            description: "Agree the scope of the 1.0 release, the date and who signs it off.",
            comments: [TicketComment(who: "Maria Lopez", ago: "yesterday",
                                     text: "Scope is agreed. The date waits for QA."),
                       TicketComment(who: "Sam Patel", ago: "3 days ago", text: "Added the checklist to the wiki.")]
        ),
        "ATL-2": TicketDetails(
            id: "ATL-2", title: "Review the pull request", project: "Atlas", priority: "Normal", type: "Task",
            state: "Open", assignee: "You", subsystem: "No subsystem", fixVersions: "Unscheduled", estimation: "—",
            spent: "40 min", reporter: "Sam Patel", created: "2 days ago", updated: "today", tags: [],
            description: "", comments: []
        )
    ]

    private static let unread = UnreadTime(
        active: [UnreadItem(kind: .app, name: "Figma", via: "", minutes: 45),
                 UnreadItem(kind: .app, name: "Terminal", via: "", minutes: 30),
                 UnreadItem(kind: .chat, name: "Team chat", via: "Slack", minutes: 25),
                 UnreadItem(kind: .site, name: "docs.example.com", via: "", minutes: 15)],
        passive: [UnreadItem(kind: .app, name: "Music", via: "", minutes: 60),
                  UnreadItem(kind: .site, name: "news.example.com", via: "", minutes: 10)]
    )

    private static let groups = [
        ConnectorGroup(title: "Coding tools", tools: [
            ConnectorTool(name: "Claude Code", reads: "Your sessions and their folders", acts: [],
                          cant: "Edit your files", connected: true, on: true),
            ConnectorTool(name: "Cursor", reads: "Your chats in the editor",
                          acts: [ToolAct(text: "Open a file", asksFirst: true)], cant: "", connected: true, on: false)
        ]),
        ConnectorGroup(title: "Work communication", tools: [
            ConnectorTool(name: "Slack", reads: "Channels you chose and your direct messages",
                          acts: [ToolAct(text: "Send a message", asksFirst: true)], cant: "", connected: true,
                          on: true),
            ConnectorTool(name: "Teams", reads: "Nothing yet", acts: [], cant: "", connected: false, on: false)
        ]),
        ConnectorGroup(title: "Personal communication", tools: [
            ConnectorTool(name: "Telegram", reads: "Nothing yet", acts: [], cant: "", connected: false, on: false)
        ])
    ]

    private static let setup = DashboardSetup(
        built: true, sessions: 54, found: "6 projects, 4 trackers and 22 h of tracked time."
    )
}
#endif
