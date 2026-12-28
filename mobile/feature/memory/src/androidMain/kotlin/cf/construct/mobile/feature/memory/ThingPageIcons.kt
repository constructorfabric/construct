package cf.construct.mobile.feature.memory

import androidx.compose.ui.graphics.vector.ImageVector
import cf.construct.mobile.core.designsystem.LUCIDE_CIRCLE
import cf.construct.mobile.core.designsystem.lucide

/** The icon of a kind of thing, as the design draws each. */
internal fun kindIcon(kind: String): ImageVector =
    when (kind) {
        "project" -> ThingIcons.project
        "product" -> ThingIcons.product
        "activity" -> ThingIcons.activity
        "team" -> ThingIcons.people
        "competitor" -> ThingIcons.competitor
        "person" -> ThingIcons.person
        "customer" -> ThingIcons.customer
        "partner" -> ThingIcons.promises
        else -> ThingIcons.other
    }

/** The Lucide icons of the design: of the cards of a thing's page, the kinds of things and the search. */
internal object ThingIcons {
    val summary =
        lucide("note", "M16 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V8Z", "M15 3v4a2 2 0 0 0 2 2h4")
    val decisions = lucide("circle-check", "M21.801 10A10 10 0 1 1 17 3.335", "m9 11 3 3L22 4")
    val actions = lucide("list-checks", "m3 17 2 2 4-4", "m3 7 2 2 4-4", "M13 6h8", "M13 12h8", "M13 18h8")
    val promises =
        lucide(
            "handshake",
            "m11 17 2 2a1 1 0 1 0 3-3",
            "m14 14 2.5 2.5a1 1 0 1 0 3-3l-3.88-3.88a3 3 0 0 0-4.24 0l-.88.88a1 1 0 1 1-3-3l2.81-2.81" +
                "a5.79 5.79 0 0 1 7.06-.87l.47.28a2 2 0 0 0 1.42.25L21 4",
            "m21 3 1 11h-2",
            "M3 3 2 14l6.5 6.5a1 1 0 1 0 3-3",
            "M3 4h8",
        )
    val followUps = lucide("reply", "M9 17 4 12 9 7", "M20 18v-2a4 4 0 0 0-4-4H4")
    val questions = lucide("help", LUCIDE_CIRCLE, "M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3", "M12 17h.01")
    val people =
        lucide(
            "users",
            "M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2",
            "M5 7a4 4 0 1 0 8 0a4 4 0 1 0-8 0",
            "M22 21v-2a4 4 0 0 0-3-3.87",
            "M16 3.13a4 4 0 0 1 0 7.75",
        )
    val related = lucide("link", "M9 17H7A5 5 0 0 1 7 7h2", "M15 7h2a5 5 0 1 1 0 10h-2", "M8 12h8")
    val learned =
        lucide("database", "M3 5a9 3 0 1 0 18 0a9 3 0 1 0-18 0", "M3 5V19A9 3 0 0 0 21 19V5", "M3 12A9 3 0 0 0 21 12")
    val ask =
        lucide(
            "sparkles",
            "M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5" +
                "l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964" +
                "L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z",
            "M20 3v4",
            "M22 5h-4",
            "M4 17v2",
            "M5 18H3",
        )

    val project =
        lucide(
            "folder",
            "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13" +
                "a2 2 0 0 0 2 2Z",
        )
    val product =
        lucide(
            "package",
            "M11 21.73a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8" +
                "a2 2 0 0 0 1 1.73z",
            "M12 22V12",
            "M3.29 7 12 12 20.71 7",
            "m7.5 4.27 9 5.15",
        )
    val activity =
        lucide(
            "repeat",
            "m17 2 4 4-4 4",
            "M3 11v-1a4 4 0 0 1 4-4h14",
            "m7 22-4-4 4-4",
            "M21 13v1a4 4 0 0 1-4 4H3",
        )
    val competitor =
        lucide(
            "target",
            LUCIDE_CIRCLE,
            "M6 12a6 6 0 1 0 12 0a6 6 0 1 0-12 0",
            "M10 12a2 2 0 1 0 4 0a2 2 0 1 0-4 0",
        )
    val person = lucide("user", "M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2", "M8 7a4 4 0 1 0 8 0a4 4 0 1 0-8 0")
    val customer =
        lucide(
            "building",
            "M6 22V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v18Z",
            "M6 12H4a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2h2",
            "M18 9h2a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-2",
            "M10 6h4",
            "M10 10h4",
            "M10 14h4",
            "M10 18h4",
        )
    val other =
        lucide(
            "layers",
            "M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9" +
                "a1 1 0 0 0 0-1.83z",
            "m22 12.5-8.58 3.91a2 2 0 0 1-1.66 0L2 12.5",
            "m22 17.5-8.58 3.91a2 2 0 0 1-1.66 0L2 17.5",
        )
    val tracked = lucide("clock", LUCIDE_CIRCLE, "M12 6v6l4 2")
    val search = lucide("search", "M3 11a8 8 0 1 0 16 0a8 8 0 1 0-16 0", "m21 21-4.3-4.3")
    val more =
        lucide(
            "ellipsis-vertical",
            "M11 12a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
            "M11 5a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
            "M11 19a1 1 0 1 0 2 0a1 1 0 1 0-2 0",
        )
}
