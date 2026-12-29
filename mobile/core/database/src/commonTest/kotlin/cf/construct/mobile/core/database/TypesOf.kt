package cf.construct.mobile.core.database

/** The chats of the computer as the sync writes them. */
internal fun CopyStore.chatsOf(update: ChatsUpdate) = TypeUpdate("chats", update.token) { replaceChats(update) }

/** The Memory of the computer as the sync writes it. */
internal fun CopyStore.factsOf(update: FactsUpdate) = TypeUpdate("things", update.token) { replaceFacts(update) }

/** The dashboard of the computer as the sync writes it. */
internal fun CopyStore.dashboardOf(update: DashboardUpdate) =
    TypeUpdate("numbers", update.token) { replaceDashboard(update) }
