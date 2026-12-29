package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FactsUpdate
import cf.construct.mobile.core.model.MemoryFacts

/** A thing of the computer's linked profile. */
internal const val THING_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.memory.thing.v1~"

/** A link from one thing to another. */
internal const val LINK_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.memory.link.v1~"

/** A tool that taught the profile a thing. */
internal const val LEARNED_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.memory.learned.v1~"

/** The Memory of the computer: the things of its linked profile, with the links between them and what taught them. */
internal class Things(
    private val copy: CopyStore,
) : SyncType {
    override val id = THING_TYPE

    override val step = SyncStep.MEMORY

    override fun counts(one: SyncedObject) = thing(one) != null

    override fun keptToken(): String? = copy.syncRecord().factsToken

    override fun read(
        objects: List<SyncedObject>,
        more: TypeReader,
    ): () -> Unit {
        val things = objects.mapNotNull(::thing)
        val ids = things.mapTo(HashSet()) { it.factId }
        // A link or a source of a thing that is not in the copy would point at nothing.
        val links = more.beside(LINK_TYPE).mapNotNull(::link).filter { it.from in ids && it.to in ids }
        val learned = more.beside(LEARNED_TYPE).mapNotNull(::learned).filter { it.factId in ids }
        more.progress(things.size, things.size, done = true)
        val update = FactsUpdate(more.token, MemoryFacts(things, null, links, learned))
        return { copy.replaceFacts(update) }
    }
}
