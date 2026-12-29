package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.SuggestionSteps

/**
 * Asks the computer what the run of a suggestion has done. It is not part of [Construct], which reads the phone's
 * copy: the steps are on the computer only, and are not to be had without it.
 */
interface StepsReader {
    /**
     * The steps of the run of the suggestion [id] that came after the one numbered [after], 0 for all; null when the
     * computer cannot be asked now or does not tell.
     */
    suspend fun steps(
        id: String,
        after: Int,
    ): SuggestionSteps?
}

/** Steps for previews, tests and a build that has no computer: those of [SuggestionSample.inProgress], or [given]. */
class FakeSteps(
    private val given: SuggestionSteps,
) : StepsReader {
    constructor() : this(SuggestionSample.steps)

    override suspend fun steps(
        id: String,
        after: Int,
    ): SuggestionSteps = given.copy(entries = given.entries.filter { it.number > after })
}
