package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.LOGGED_ALL
import cf.construct.mobile.core.model.LOGGED_NOTHING
import cf.construct.mobile.core.model.LOGGED_PARTLY
import cf.construct.mobile.core.model.LOGGED_UNKNOWN
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_CLOSED
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAsk
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.SuggestionLink
import cf.construct.mobile.core.model.SuggestionPending
import cf.construct.mobile.core.model.SuggestionRun
import kotlinx.datetime.TimeZone
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.time.Instant

class SuggestionTextTest {
    private val now = Instant.parse("2026-03-20T12:00:00Z")
    private val zone = TimeZone.UTC

    private fun ago(time: String) = agoText(Instant.parse(time), now, zone)

    @Test
    fun saysHowLongAgoInTheStepsOfTheComputerPage() {
        assertEquals("Just now", ago("2026-03-20T11:59:30Z"))
        assertEquals("Just now", ago("2026-03-20T12:30:00Z"))
        assertEquals("5 min ago", ago("2026-03-20T11:55:00Z"))
        assertEquals("59 min ago", ago("2026-03-20T11:01:00Z"))
        assertEquals("1 h ago", ago("2026-03-20T11:00:00Z"))
        assertEquals("23 h ago", ago("2026-03-19T13:00:00Z"))
        assertEquals("Yesterday", ago("2026-03-19T08:00:00Z"))
        assertEquals("2 days ago", ago("2026-03-18T23:00:00Z"))
        assertEquals("4 days ago", ago("2026-03-16T09:00:00Z"))
        assertEquals("Last week", ago("2026-03-10T09:00:00Z"))
        assertEquals("3 weeks ago", ago("2026-02-27T09:00:00Z"))
        assertEquals("5 Jan 2026", ago("2026-01-05T09:00:00Z"))
    }

    @Test
    fun countsDaysOnTheCalendarOfTheZoneOfThePhone() {
        val berlin = TimeZone.of("Europe/Berlin")
        // Under a day is counted in hours, whatever the zone.
        assertEquals("12 h ago", agoText(Instant.parse("2026-03-19T23:30:00Z"), now, berlin))
        // 23:30 UTC on the 18th is already the 19th in Berlin, so there it is yesterday.
        val earlier = Instant.parse("2026-03-18T23:30:00Z")
        assertEquals("2 days ago", agoText(earlier, now, TimeZone.UTC))
        assertEquals("Yesterday", agoText(earlier, now, berlin))
    }

    @Test
    fun aTimeThatIsNotATimeIsShownAsTheComputerSentIt() {
        assertEquals("soon", whenText("soon", now, zone))
        assertEquals("2 h ago", whenText("2026-03-20T10:00:00Z", now, zone))
    }

    @Test
    fun namesTheToolsAndLeavesUnknownOnesAsSent() {
        assertEquals("Claude Code", connectorName("claude-code"))
        assertEquals("Window text", connectorName("screen-text"))
        assertEquals("Time tracker", connectorName("time-tracker"))
        assertEquals("Slack", connectorName("Slack"))
    }

    private fun suggestion(
        source: String = "claude-code",
        ask: SuggestionAsk = SuggestionAsk.REQUEST,
        run: SuggestionRun? = null,
        state: String = "open",
        logged: String? = null,
    ) = Suggestion(
        id = "s1",
        ask = ask,
        from = "Anna",
        what = "Do the thing",
        source = source,
        time = "2026-03-20T10:00:00Z",
        state = state,
        run = run,
        logged = logged,
    )

    @Test
    fun saysWhereASuggestionWasSeenAndWhoItIsFrom() {
        val seen = suggestion()
        assertEquals("Seen in Claude Code, 2 h ago", whereText(seen, now, zone, onCard = false))
        assertEquals("Seen in Claude Code, 2 h ago", whereText(seen, now, zone, onCard = true))
        assertEquals("From Anna", bylineText(seen))
        assertEquals("Your idea", bylineText(suggestion(ask = SuggestionAsk.IDEA)))

        val tracker = suggestion(source = "time-tracker")
        assertEquals("From your Time tracker, 2 h ago", whereText(tracker, now, zone, onCard = false))
        assertEquals("Made 2 h ago", whereText(tracker, now, zone, onCard = true))
        assertEquals("From your Time tracker", bylineText(tracker))
    }

    @Test
    fun onlyADoneRunThatDidNotLogAllOfItHasANote() {
        val done = SuggestionRun(RunStatus.DONE)
        assertEquals(RowNote.NONE, loggedNote(suggestion(run = done, logged = LOGGED_ALL)))
        assertEquals(RowNote.NONE, loggedNote(suggestion(run = done, logged = null)))
        assertEquals(RowNote.PARTLY_SUBMITTED, loggedNote(suggestion(run = done, logged = LOGGED_PARTLY)))
        assertEquals(RowNote.NOTHING_SUBMITTED, loggedNote(suggestion(run = done, logged = LOGGED_NOTHING)))
        assertEquals(RowNote.NOT_CONFIRMED, loggedNote(suggestion(run = done, logged = LOGGED_UNKNOWN)))
        assertEquals(RowNote.NOT_CONFIRMED, loggedNote(suggestion(run = done, logged = "new-word")))
        // No run, a run still going and a failed run have said nothing about the time.
        assertEquals(RowNote.NONE, loggedNote(suggestion(state = STATE_CLOSED, logged = LOGGED_PARTLY)))
        assertEquals(
            RowNote.NONE,
            loggedNote(suggestion(run = SuggestionRun(RunStatus.RUNNING), logged = LOGGED_PARTLY)),
        )
        assertEquals(
            RowNote.NONE,
            loggedNote(suggestion(run = SuggestionRun(RunStatus.FAILED), logged = LOGGED_PARTLY)),
        )
    }

    @Test
    fun wordsTheNotes() {
        assertEquals("", noteText(RowNote.NONE))
        assertEquals("Working on it", noteText(RowNote.WORKING))
        assertEquals("Partly submitted", noteText(RowNote.PARTLY_SUBMITTED))
        assertEquals("Nothing submitted", noteText(RowNote.NOTHING_SUBMITTED))
        assertEquals("Not confirmed", noteText(RowNote.NOT_CONFIRMED))
    }

    @Test
    fun wordsTheMinutesOfAPlannedLine() {
        assertEquals("40 min", plannedMinutes(40))
        assertEquals("2 h", plannedMinutes(120))
        assertEquals("1 h 35 min", plannedMinutes(95))
        assertEquals("ROL-7, 2026-03-19: 1 h 35 min", plannedLine(SuggestionPending("ROL-7", "2026-03-19", 95)))
    }

    @Test
    fun aNewCardAfterAFailedRunSaysWhyItFailed() {
        val failed = suggestion(run = SuggestionRun(RunStatus.FAILED, message = "no folder"))
        val card = cardOf(failed, now, zone)
        assertEquals(SuggestionGroup.NEW, card.group)
        assertEquals("The last run failed: no folder", card.problem)
        assertEquals("", card.answer)
    }

    @Test
    fun aTimeCardListsTheLinesAPressAddsAndAfterwardsWhatIsLeft() {
        val lines = listOf(SuggestionPending("ROL-7", "2026-03-19", 40))
        val new =
            suggestion(
                source = "time-tracker",
            ).copy(pending = lines, links = listOf(SuggestionLink("t1", "Atlas")))
        val newCard = cardOf(new, now, zone)
        assertEquals(listOf("ROL-7, 2026-03-19: 40 min"), newCard.timeLines)
        assertEquals(
            "A press adds these lines, as the Time tracker stood at the last look. It counts again when it runs.",
            newCard.timeNote,
        )
        assertEquals(listOf("Atlas"), newCard.linked)

        val partly = new.copy(run = SuggestionRun(RunStatus.DONE, message = "Logged some"), logged = LOGGED_PARTLY)
        val doneCard = cardOf(partly, now, zone)
        assertEquals("No report says these lines are in your tracker.", doneCard.timeNote)
        assertEquals(RowNote.PARTLY_SUBMITTED, doneCard.note)
        assertEquals("Logged some", doneCard.answer)

        val all = partly.copy(logged = LOGGED_ALL)
        assertEquals(emptyList(), cardOf(all, now, zone).timeLines)
        assertEquals("", cardOf(all, now, zone).timeNote)
    }

    @Test
    fun namesTheThreeListsAndSaysWhatEachOneIsWhenItIsEmpty() {
        assertEquals(listOf("New", "In progress", "Done"), SuggestionGroup.entries.map(::groupLabel))
        assertEquals(
            listOf("Nothing new", "Nothing in progress", "Nothing done yet"),
            SuggestionGroup.entries.map(::emptyText),
        )
    }

    @Test
    fun aCardTheComputerShortenedSaysSoAndOneItSentWholeDoesNot() {
        assertEquals(false, cardOf(suggestion(), now, zone).cut)
        assertEquals(true, cardOf(suggestion().copy(cut = true), now, zone).cut)
        assertEquals(
            "The computer shortened this card to send it, so some of it is missing.",
            CUT_NOTE,
        )
    }
}
