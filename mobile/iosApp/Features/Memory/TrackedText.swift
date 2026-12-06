import ConstructShared
import Foundation

/// The words of what the Time tracker counted for a thing, as the computer's page and the Android page word them.
enum TrackedText {
    static let badge = "Time tracker"
    static let tasksTitle = "Tasks this week and last week"
    static let trackerOnlyNote =
        "Only the Time tracker knows this one: it is not in your memory yet, "
        + "so it has no notes, people or links of its own."
    static let showLess = "Show less"

    /// The button that opens the rows a list holds back.
    static func showMore(_ hidden: Int) -> String { "Show full history (\(hidden) more)" }

    /// Whole minutes the way the computer's page shows time: `45 min`, `4 h`, `1 h 5 min`.
    static func time(_ minutes: Int32) -> String {
        if minutes < 60 { return "\(minutes) min" }
        return minutes % 60 == 0 ? "\(minutes / 60) h" : "\(minutes / 60) h \(minutes % 60) min"
    }

    /// The time of each week: "this week 2 h, last week 4 h".
    static func weeks(_ weeks: TrackedWeeks) -> String {
        "this week \(time(weeks.thisWeek)), last week \(time(weeks.lastWeek))"
    }

    /// The title of the things of one kind a counted thing is linked to.
    static func linkedTitle(_ kind: String) -> String {
        switch kind {
        case "project": return "Projects"
        case "product": return "Products"
        default: return "Activities"
        }
    }

    /// The first entries of a list, and "+3 more" when there are more.
    static func peek(_ shown: [String], more: Int32) -> String {
        (shown + (more > 0 ? ["+\(more) more"] : [])).joined(separator: ", ")
    }

    /// A link with its time: "Planning 2 h".
    static func link(_ link: TrackedLink) -> String {
        "\(link.name) \(time(link.minutes))"
    }

    /// What a task says besides its name: the other things it names, its ticket and its time.
    static func details(_ task: PageTrackedTask) -> String {
        (task.details + [time(task.minutes)]).joined(separator: " · ")
    }
}
