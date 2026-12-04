package cf.construct.mobile.feature.timetracker

/** The words of the four places of the plan, as the computer's matrix has them. */
internal object PlanText {
    fun title(quadrant: Quadrant) =
        when (quadrant) {
            Quadrant.DO -> "Do first"
            Quadrant.SCHEDULE -> "Schedule"
            Quadrant.DELEGATE -> "Delegate"
            Quadrant.DROP -> "Drop"
        }

    fun hint(quadrant: Quadrant) =
        when (quadrant) {
            Quadrant.DO -> "Now · Urgent · Important"
            Quadrant.SCHEDULE -> "Plan it · Not urgent · Important"
            Quadrant.DELEGATE -> "Hand it over · Urgent · Not important"
            Quadrant.DROP -> "Let it go · Not urgent · Not important"
        }
}
