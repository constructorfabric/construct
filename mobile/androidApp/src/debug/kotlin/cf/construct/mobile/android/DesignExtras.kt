package cf.construct.mobile.android

import cf.construct.mobile.feature.settings.ConnectorGroup
import cf.construct.mobile.feature.settings.ConnectorTool
import cf.construct.mobile.feature.settings.DashboardSetup
import cf.construct.mobile.feature.settings.SettingsExtras
import cf.construct.mobile.feature.settings.ToolAct
import cf.construct.mobile.feature.timetracker.PlanGoal
import cf.construct.mobile.feature.timetracker.PlanState
import cf.construct.mobile.feature.timetracker.PlanTask
import cf.construct.mobile.feature.timetracker.Quadrant
import cf.construct.mobile.feature.timetracker.TicketComment
import cf.construct.mobile.feature.timetracker.TicketDetails
import cf.construct.mobile.feature.timetracker.TrackerExtras
import cf.construct.mobile.feature.timetracker.UnreadItem
import cf.construct.mobile.feature.timetracker.UnreadKind
import cf.construct.mobile.feature.timetracker.UnreadTime

/*
 * Debug builds fill the parts of the design that neither the phone nor the computer holds yet with sample data, so
 * the pages can be seen. Release builds have none (see the release source set) and hide those parts.
 */

internal fun trackerExtras(): TrackerExtras? = sampleTracker

internal fun settingsExtras(): SettingsExtras? = sampleSettings

private val sampleTracker =
    TrackerExtras(
        plan =
            PlanState(
                dayGoals =
                    listOf(
                        PlanGoal("Ship the release notes", 70),
                        PlanGoal("Review the open pull requests", 35),
                    ),
                weekGoals =
                    listOf(
                        PlanGoal("Release 1.0 is out", 55),
                        PlanGoal("Onboarding survey is analysed", 20),
                    ),
                dayTasks =
                    listOf(
                        PlanTask("Plan the release", "Atlas", "Today 15:00", Quadrant.DO),
                        PlanTask("Reply to the partner", "Atlas", "Overdue · was Mon", Quadrant.DO, overdue = true),
                        PlanTask("Size the market", "Harbor", "Tomorrow", Quadrant.SCHEDULE),
                        PlanTask("Book the offsite", "Harbor", "This week", Quadrant.DELEGATE),
                        PlanTask("Tidy the old board", "Atlas", "Someday", Quadrant.DROP, done = true),
                    ),
                weekTasks =
                    listOf(
                        PlanTask("Finish the pricing page", "Atlas", "Thu 14:00", Quadrant.DO),
                        PlanTask("Interview two customers", "Harbor", "Fri", Quadrant.SCHEDULE),
                    ),
            ),
        tickets =
            mapOf(
                "ATL-1" to
                    TicketDetails(
                        id = "ATL-1",
                        title = "Plan the release",
                        project = "Atlas",
                        priority = "Major",
                        type = "Task",
                        state = "In progress",
                        assignee = "You",
                        subsystem = "Release",
                        fixVersions = "1.0",
                        estimation = "2d",
                        spent = "1 h 35 min",
                        reporter = "Maria Lopez",
                        created = "6 days ago",
                        updated = "yesterday",
                        tags = listOf("release", "planning"),
                        description = "Agree the scope of the 1.0 release, the date and who signs it off.",
                        comments =
                            listOf(
                                TicketComment("Maria Lopez", "yesterday", "Scope is agreed. The date waits for QA."),
                                TicketComment("Sam Patel", "3 days ago", "Added the checklist to the wiki."),
                            ),
                    ),
                "ATL-2" to
                    TicketDetails(
                        id = "ATL-2",
                        title = "Review the pull request",
                        project = "Atlas",
                        priority = "Normal",
                        type = "Task",
                        state = "Open",
                        assignee = "You",
                        subsystem = "No subsystem",
                        fixVersions = "Unscheduled",
                        estimation = "—",
                        spent = "40 min",
                        reporter = "Sam Patel",
                        created = "2 days ago",
                        updated = "today",
                    ),
            ),
        unread =
            UnreadTime(
                active =
                    listOf(
                        UnreadItem(UnreadKind.APP, "Figma", minutes = 45),
                        UnreadItem(UnreadKind.APP, "Terminal", minutes = 30),
                        UnreadItem(UnreadKind.CHAT, "Team chat", via = "Slack", minutes = 25),
                        UnreadItem(UnreadKind.SITE, "docs.example.com", minutes = 15),
                    ),
                passive =
                    listOf(
                        UnreadItem(UnreadKind.APP, "Music", minutes = 60),
                        UnreadItem(UnreadKind.SITE, "news.example.com", minutes = 10),
                    ),
            ),
    )

private val sampleSettings =
    SettingsExtras(
        collecting = true,
        groups =
            listOf(
                ConnectorGroup(
                    "Coding tools",
                    listOf(
                        ConnectorTool("Claude Code", "Your sessions and their folders", cant = "Edit your files"),
                        ConnectorTool(
                            "Cursor",
                            "Your chats in the editor",
                            acts = listOf(ToolAct("Open a file", asksFirst = true)),
                            on = false,
                        ),
                    ),
                ),
                ConnectorGroup(
                    "Work communication",
                    listOf(
                        ConnectorTool(
                            "Slack",
                            "Channels you chose and your direct messages",
                            acts = listOf(ToolAct("Send a message", asksFirst = true)),
                        ),
                        ConnectorTool("Teams", "Nothing yet", connected = false, on = false),
                    ),
                ),
                ConnectorGroup(
                    "Personal communication",
                    listOf(ConnectorTool("Telegram", "Nothing yet", connected = false, on = false)),
                ),
            ),
        setup = DashboardSetup(built = true, sessions = 54, found = "6 projects, 4 trackers and 22 h of tracked time."),
    )
