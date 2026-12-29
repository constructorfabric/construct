package cf.construct.mobile.core.database

/** The chats of the computer as the sync writes them. */
internal fun CopyStore.chatsOf(update: ChatsUpdate) = TypeUpdate("chats", update.token) { replaceChats(update) }
