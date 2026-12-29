package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.TypeUpdate
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** An object of the sync: its [id] among the objects of its type, and what it is. */
data class SyncedObject(
    val id: String,
    val body: JsonObject,
)

/**
 * A type the phone reads from the computer. The sync asks for its objects when the computer's token for them changed,
 * and knows nothing else of it: a new type is one more of these, given to the [SyncEngine]. Its objects are in tables
 * of the copy, which empties them when the computer erases them or another one is paired.
 */
interface SyncType {
    /** The GTS id of the type with its version. A type of the computer that the phone has none of is not read. */
    val id: String

    /** The step of the sync that reading this type is, when the person is told how far it is. */
    val step: SyncStep? get() = null

    /** Whether the [step] counts this object while the pages come: one the phone cannot read is not copied. */
    fun counts(one: SyncedObject): Boolean = true

    /** The token the copy keeps for the objects it holds; null when it holds none of them. */
    fun keptToken(): String?

    /**
     * Every object of the type, in the computer's order. An object the phone cannot read is left out. What is given
     * back writes them into the copy, in the one transaction of the whole sync. [more] reads what belongs to them.
     */
    fun read(
        objects: List<SyncedObject>,
        more: TypeReader,
    ): () -> Unit
}

/** What a type can ask for while its objects are read. */
interface TypeReader {
    /** The token the computer gave for the objects. */
    val token: String

    /**
     * The objects of [type] that belong to the object [owner], from the position [from] on, as they are at [token]:
     * when they changed meanwhile, all of it is read again.
     */
    fun belongingTo(
        owner: String,
        type: String,
        from: Int = 0,
    ): List<SyncedObject>

    /**
     * Every object of another [type] that the computer keeps with these and has no token of its own for, as they are at
     * [token]: when they changed meanwhile, all of it is read again.
     */
    fun beside(type: String): List<SyncedObject>

    /** Tells how many objects of the [SyncType.step] are copied, of how many. */
    fun progress(
        copied: Int,
        total: Int,
        done: Boolean = false,
    )
}

internal const val OBJECTS = "sync-objects"

/** The most times a part is read again when it keeps changing under the reader. */
private const val MAX_READS = 3

/**
 * Reads a part when the computer can give it (it has a token) and the copy does not hold that token. A part the
 * computer cannot give now is left as it is, and read at a later sync: the others are not held back by it.
 */
internal fun <T> changed(
    now: String?,
    kept: String?,
    read: () -> T,
): T? = if (now == null || now == kept) null else readAgainWhenPartsMoved(read)

private fun <T> readAgainWhenPartsMoved(read: () -> T): T? {
    repeat(MAX_READS) {
        try {
            return read()
        } catch (_: PartChanged) {
            // The pages did not fit together: read it again.
        } catch (_: PartUnavailable) {
            return null
        }
    }
    throw Cut()
}

/** Reads the types the phone knows of the ones the computer has, each when it changed. */
internal fun ComputerChannel.typeUpdates(
    types: List<SyncType>,
    check: Check,
    progress: (StepProgress) -> Unit,
): List<TypeUpdate> =
    types.mapNotNull { type ->
        changed(check.types[type.id], stored { type.keptToken() }) { typeUpdate(type, progress) }
    }

private fun ComputerChannel.typeUpdate(
    type: SyncType,
    progress: (StepProgress) -> Unit,
): TypeUpdate {
    fun tell(
        copied: Int = 0,
        total: Int? = null,
        done: Boolean = false,
    ) = type.step?.let { progress(StepProgress(it, copied, total, done)) } ?: Unit
    tell()
    val read = objects(type.id, counted = { syncedObject(it)?.let(type::counts) == true }) { tell(it) }
    val more =
        object : TypeReader {
            override val token = read.token

            override fun belongingTo(
                owner: String,
                type: String,
                from: Int,
            ) = objects(type, owner, from, token).items.mapNotNull(::syncedObject)

            override fun beside(type: String) = objects(type, token = token).items.mapNotNull(::syncedObject)

            override fun progress(
                copied: Int,
                total: Int,
                done: Boolean,
            ) = tell(copied, total, done)
        }
    return TypeUpdate(type.id, read.token, type.read(read.items.mapNotNull(::syncedObject), more))
}

/** Every object of a type, or every one that belongs to [owner], from [from] on and at [token]. */
private fun ComputerChannel.objects(
    type: String,
    owner: String? = null,
    from: Int = 0,
    token: String? = null,
    counted: (JsonObject) -> Boolean = { true },
    onItems: (Int) -> Unit = {},
): Pages =
    allPages(from, token, counted, onItems) { after, pinned ->
        page(
            buildJsonObject {
                put("cmd", OBJECTS)
                put("type", type)
                if (owner != null) put("of", owner)
                if (after > 0) put("after", after)
                if (pinned != null) put("token", pinned)
            },
        )
    }

private fun syncedObject(item: JsonObject): SyncedObject? {
    val id = item.text("id") ?: return null
    return (item["body"] as? JsonObject)?.let { SyncedObject(id, it) }
}
