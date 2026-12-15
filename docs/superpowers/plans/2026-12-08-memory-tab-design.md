# Memory tab: the new Construct Mobile design — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Memory tab on iPhone and Android look and behave like the Memory screens of the design page.

**Architecture:** Shared Kotlin (`feature/memory`, `feature/chat`) drops the Work/Personal split in favour of one list of every kind, and gains the few values the design needs: the tools on each card, the overdue count, a thing's lead mark, and the page below. Each app then redraws its list page and thing page from that state. "Ask Construct" crosses from Memory to Chat only through the app shell (`RootView.swift`, `MainActivity.kt`/`ChatRoute.kt`), because a feature may not use another feature (`tools/check_structure.py`, rule 1).

**Tech Stack:** Kotlin Multiplatform (commonMain + kotlin.test), SwiftUI (iOS 16 target, SKIE), Jetpack Compose (Material 3).

**Spec:** `~/Downloads/construct-mobile-1796379120940.html`, in particular the CSS under `/* ---------- Memory ---------- */` and `/* memory */` and the JS `// ================= Memory =================` (`memoryPage`, `itemRow`, `itemPage`). Read them before each UI task. Decisions made with the user on 2026-12-08:

1. Remove the Work/Personal switch on both apps: one list of every kind, as in the design.
1. Build **Ask Construct**. Leave **Forget** out; the phone cannot delete from the computer's profile.
1. Change iPhone and Android in this work.

## Global Constraints

- Follow `mobile/README.md` § Rules. A feature uses no other feature. A screen names no store, holder or `Construct` type. A screen has no colour or size literal: sizes come from `ConstructTheme` on iOS and the theme or design system on Android.
- iOS deployment target is 16.0, so use only SF Symbols available on iOS 16. `handshake` is iOS 17; do not use it.
- Copy is fixed by the design: "Search N things Construct knows", "Construct learns this from your connected tools.", "Choose what it reads", "Ask Construct", "Show full history (N more)", "Show less", "Latest decisions", "Next actions", "Promises", "Follow-ups", "Metrics", "Open questions", "Who is working on what", "Now", "Related", "Learned from", "Summary".
- The chat draft from Ask Construct is exactly `About “<name>”: ` (curly quotes, trailing space).
- Tab labels: `person` → "Colleagues"; the persons of Personal → "People". The other labels stay as they are.
- Use no brand logos of third-party tools. A tool is a round lettered mark, the design's `.logo .mark` fallback.
- Status badge tones: Active/Live/Beta are success; In development/Pilot are info; every other status, **Abandoned included**, is neutral with **no dot**. An abandoned card keeps its muted title and 0.85 opacity.
- Before committing, create a branch from `main` (`feat/mobile-memory-design`); do not commit on `main`. Commit messages are Conventional Commits with the `(mobile)` scope, like `git log`.

## Prerequisites (the person does these; do not install anything without asking)

- Xcode 27.2 with the iOS 27.2 runtime, selected with `xcode-select -s`. Then `brew install xcodegen swiftlint openjdk@17`.
- `export JAVA_HOME=$(/usr/libexec/java_home -v 17)` in every shell that runs Gradle or `xcodebuild`.
- Until these exist, a Swift or Android task can be written but not verified. Report it as unverified; never as done.

## Review Focus

1. **A person whose space is personal must not land in Colleagues**, and a work person must not land in People. The two must never merge into one chip. *(Task 1 test.)*
1. **Ask Construct pressed while the chat is answering** must not wipe the answer or the draft. *(Task 3 test.)*
1. **Ask Construct pressed before the Chat tab was ever opened** must still put the draft into the chat. On iPhone the Chat page may not exist yet when the request is made. *(Task 5 UI test and the `.onAppear` path.)*
1. **A thing opened from another thing**: Back must name the page below ("Project", not "Memory"), and must show "Memory" once the list is below. *(Task 2 test.)*
1. **A computer that sends only the old four-category facts** (no linked profile) must still list them, after the named kinds. *(Task 1 keeps `theOldFactsOfAComputerWithoutAProfileAreListedByTheirKinds` green.)*

______________________________________________________________________

### Task 1: One list of every kind (shared)

**Files:**

- Modify: `mobile/feature/memory/src/commonMain/kotlin/cf/construct/mobile/feature/memory/MemoryRows.kt` (`tabKinds`, `Book.tabs`, `Book.sections`)
- Modify: `.../memory/MemoryHolder.kt` (remove `space`, `spaceChosen`, `opened`, `chooseSpace`, `openOnTheSpaceWithThings`)
- Modify: `.../memory/MemoryState.kt` (remove `MemoryState.space`; update the KDoc of `MemoryTab`, `tabs`, `kind`, `total`)
- Test: `mobile/feature/memory/src/commonTest/kotlin/cf/construct/mobile/feature/memory/MemoryTabsTest.kt`, `MemoryTrackerTest.kt` (line ~87 uses `chooseSpace`)

**Interfaces:**

- Produces: `const val PERSONAL_PEOPLE = "person:personal"`, top-level in `MemoryRows.kt`. Swift sees it as `MemoryRowsKt.PERSONAL_PEOPLE`. It is the tab and section kind of a `person` whose space is personal.

- Produces: `internal fun MemoryFact.tabKind(): String`.

- Produces: `Book.tabs(): List<MemoryTab>` and `Book.sections(kind: String?, search: String, now: Instant, zone: TimeZone): List<MemorySection>`.

- Produces: `MemoryHolder.chooseKind(kind: String?)`, unchanged in signature, now checked against `book.tabs()`. `chooseSpace` no longer exists.

- Produces: `MemoryState` has no `space`. `MemorySpace` stays: `ThingPage.space` and `PageRelated.space` use it.

- Tab order: `project, product, activity, team, competitor, person, customer, partner, PERSONAL_PEOPLE`, then `LEGACY_KINDS`, then any other kind by name, case-insensitive. Things of one kind from both spaces share a tab, except persons.

- [ ] **Step 1: Write the failing tests** in `MemoryTabsTest.kt`. Use the file's existing `holder(...)`/`thing(...)` helpers.

  - `everyKindOfWorkAndPersonalIsInOneList`: things `project Atlas (work)`, `project Garden (personal)`, `activity Running (personal)`, `person Maria (work)`, `person Sam (personal)`. Assert `tabs == [MemoryTab("project",2), MemoryTab("activity",1), MemoryTab("person",1), MemoryTab(PERSONAL_PEOPLE,1)]`. Assert the `project` section rows are named `["Atlas","Garden"]`.
  - `aPersonOfPersonalIsInPeopleAndOneOfWorkOrNoSpaceInColleagues`: `person Sam (personal)`, `person Lee (null space)`. Assert the `person` section is `["Lee"]` and the `PERSONAL_PEOPLE` section is `["Sam"]`.
  - `choosingPeopleListsOnlyThePersonsOfPersonal`: `chooseKind(PERSONAL_PEOPLE)` gives one section, kind `PERSONAL_PEOPLE`.
  - `theOtherKindsOfBothSpacesFollowTheNamedOnesByName`: `workflow (personal)`, `hobby (work)`, `Garden (personal)`, `project (work)`. Assert tab kinds `["project","Garden","hobby","workflow"]`.
  - `searchStaysWhenAnotherKindIsChosen` replaces `searchStaysWhenAnotherKindIsChosenAndIsClearedByAnotherSpace`.
  - Delete `theFirstGoodReadOpensPersonalWhenWorkHasNothing`, `aSpaceTheyChoseIsNotReplacedByTheFirstRead`, `personalHasItsOwnTabsInTheOrderOfTheComputersPage`, `theOtherKindsOfAPersonalSpaceFollowTheNamedOnesByName` and `aThingWithNoSpaceCountsAsWork`; the new tests cover them. Remove every `chooseSpace` and `state.space` use, including in `MemoryTrackerTest.kt`.

- [ ] **Step 2: Run them and see them fail.** Run `cd mobile && ./gradlew :feature:memory:testAndroidHostTest --tests '*MemoryTabsTest*'`. Expected: compile errors or failures on the new tests.

- [ ] **Step 3: Implement** the interfaces above. `Book.sections` groups by `tabKind()`. Search matches as before (name, summary, status).

- [ ] **Step 4: Run the whole module and see it pass.** Run `./gradlew :feature:memory:allTests`. Expected: BUILD SUCCESSFUL. `MemoryHolderTest`, `MemoryCardTest`, `MemoryTrackerTest` and the legacy-facts test stay green.

- [ ] **Step 5: Commit.** `feat(mobile): list every kind of Work and Personal together on the Memory page`. The apps do not compile until Tasks 4 and 7. Commit them on the same branch before pushing.

### Task 2: What the design needs from the state (shared)

**Files:**

- Modify: `.../memory/MemoryState.kt`, `ThingPage.kt`, `MemoryRows.kt`, `MemoryHolder.kt`, `MemoryPeople.kt`
- Test: `MemoryCardTest.kt`, `MemoryHolderTest.kt`, `ThingPageTest.kt`

**Interfaces:**

- Produces: `data class ThingMark(val initials: String, val shade: Int)`, built with the existing `initials(name)` and `shadeOf(name)`.

- Produces: `ThingPage.mark: ThingMark`, `PageWorking.mark: ThingMark` and `PageRelated.mark: ThingMark`.

- Produces: `MemoryRow.tools: List<String>`: the tools that taught the profile the thing, worded as `learnedFrom` words them, the highest count first, at most `TOOLS_SHOWN = 3`. `Book` takes `learned: List<MemoryLearned> = emptyList()`.

- Produces: `MemoryState.overdue: Int`: the open, undone commitments past their due day, summed over every thing of the book (`commitmentOf(...)` with today in the book's zone, `tone == OVERDUE && !done`).

- Produces: `data class PageBelow(val kind: String, val space: MemorySpace)` and `MemoryState.below: PageBelow?`. It is the thing under the open page, or null when the list is under it or no page is open.

- [ ] **Step 1: Write the failing tests.**

  - `MemoryCardTest.aCardListsTheToolsThatTaughtItTheMostFirstAndAtMostThree`: learned `[editor×1, Zulip×8, Outlook×3, Zoom×5]` gives `tools == ["Zulip","Zoom","Outlook"]`. A raw id such as `mcp.manage_facts` becomes "AI tool".
  - `MemoryHolderTest.theOverdueCountAddsTheOpenPastItemsOfEveryThing`: two things. One has an action due yesterday plus a done action due last week. The other has a promise due 3 days ago. Assert `state.overdue == 2`.
  - `MemoryHolderTest.theBackOfAPageOpenedFromAnotherNamesTheOneBelow`: `openThing("p1")` gives `below == null`. Then `openThing("c1")` (a work person) gives `below == PageBelow("project", WORK)`. `back()` gives `below == null`.
  - `ThingPageTest.aPageAndItsPeopleAndRelatedThingsHaveMarks`: page name "Maria Lopez" gives `mark == ThingMark("ML", shadeOf("Maria Lopez"))`. Same for one working person and one related thing.

- [ ] **Step 2: Run** `./gradlew :feature:memory:allTests`. Expected: FAIL.

- [ ] **Step 3: Implement** the interfaces above. The holder passes `learned` into `Book`.

- [ ] **Step 4: Run** `./gradlew :feature:memory:allTests`. Expected: PASS.

- [ ] **Step 5: Commit.** `feat(mobile): give the Memory state the tools, the overdue count, the marks and the page below`

### Task 3: Ask Construct starts a chat about a thing (shared)

**Files:**

- Modify: `mobile/feature/chat/src/commonMain/kotlin/cf/construct/mobile/feature/chat/ChatHolder.kt`
- Test: `mobile/feature/chat/src/commonTest/kotlin/cf/construct/mobile/feature/chat/ChatHolderTest.kt`

**Interfaces:**

- Produces: `fun ask(about: String)`. It does what `newChat()` does, then sets `draft = "About “$about”: "`. While `answering` or `deleting` it does nothing, as `newChat` does.

- [ ] **Step 1: Write the failing tests.** `askStartsANewChatWithTheThingInTheDraft`: from an open thread, `ask("Atlas")` gives a fresh empty thread and `draft == "About “Atlas”: "`. `askWhileAnsweringLeavesTheChatAsItIs`: while an answer streams, `ask("Atlas")` leaves the thread and the draft unchanged.

- [ ] **Step 2: Run** `./gradlew :feature:chat:allTests --tests '*ChatHolderTest*'`. Expected: FAIL.

- [ ] **Step 3: Implement** `ask`.

- [ ] **Step 4: Run** the same command. Expected: PASS.

- [ ] **Step 5: Commit.** `feat(mobile): start a chat about a thing with Ask Construct`

### Task 4: iPhone Memory list as in the design

**Files:**

- Modify: `mobile/iosApp/Features/Memory/MemoryScreen.swift`: remove `spaces` and the `state.tabs.isEmpty` branch. Add the "Choose what it reads" link after `SectionNote(MemoryText.learnsFrom)`. It is a `.linkForeground` button that calls `actions.openSettings`.

- Modify: `MemoryPage.swift`: `MemoryActions` loses `chooseSpace` and gains `openSettings: () -> Void`, which `MemoryPage.init` takes.

- Modify: `mobile/iosApp/App/RootView.swift`: pass `openSettings: { selected = .settings }`.

- Modify: `MemoryCard.swift`: `tone` returns `.neutral` for Abandoned, and the status badge has `dot: tone != .neutral`. Add a foot row: people on the leading side and `ToolMarks(tools: row.tools)` on the trailing side, as in `.mem-foot`. `ToolMarks` draws round marks (new `ConstructTheme.ControlSize.toolMark = 16`) with the first letter of each tool, tinted by `ConstructTheme.slice` of the tool name's shade.

- Modify: `MemoryText.swift`: `tab(_ kind: String)` and `sectionLabel(_ kind: String, count: Int)` with no space. Map `"person"` to "Colleagues" and `MemoryRowsKt.PERSONAL_PEOPLE` to "People". Add `chooseWhatItReads = "Choose what it reads"`. Remove `space(_:)` and `emptySpace(_:)`.

- Test: `mobile/iosApp/Tests/MemoryTextTests.swift`

- [ ] **Step 1: Update `MemoryTextTests`.** Use `tab("person") == "Colleagues"`, `tab(MemoryRowsKt.PERSONAL_PEOPLE) == "People"`, `sectionLabel(MemoryRowsKt.PERSONAL_PEOPLE, count: 1) == "People · 1"`. Delete the `space` and `emptySpace` asserts. Add `MemoryCard.tone("Abandoned") == .neutral`.

- [ ] **Step 2: Implement** the file changes above.

- [ ] **Step 3: Verify.** Run `cd mobile && ./iosApp/check.sh`. Expected: no structure or SwiftLint findings. Then run `cd iosApp && xcodegen generate && xcodebuild -project Construct.xcodeproj -scheme Construct -destination 'platform=iOS Simulator,name=<sim>' test -only-testing:ConstructTests/MemoryTextTests`. Expected: `** TEST SUCCEEDED **`.

- [ ] **Step 4: Commit.** `feat(mobile): draw the iPhone Memory list as in the new design`

### Task 5: iPhone thing page as in the design, with Ask Construct

Mirror Android's `ThingPageScreen.kt`, which already has the hero, cards, entries, metric tiles and folded lists, then add what the design adds. Ask Construct works end to end in this task.

**Files:**

- Rewrite: `mobile/iosApp/Features/Memory/ThingPageScreen.swift`. It takes `page: ThingPage`, `below: PageBelow?`, `open`, `back` and `ask: (String) -> Void`.
- Create: `mobile/iosApp/Features/Memory/ThingPageParts.swift` with:
  - `ThingLead`: a 36-pt round avatar of `mark.initials` for `person`, otherwise a tile with the kind's symbol, coloured `ConstructTheme.slice(mark.shade)`. It has a `small` variant of 28 pt.
  - `ThingCard`: a card head with a muted 18-pt symbol and a title, an optional trailing action, then rows.
  - `ThingEntry`: a done check `checkmark.circle.fill` in `.success`, the main text struck through when done, an optional extra line, and a wrapping meta line.
  - `DueBadge`: overdue is danger, soon is warning, otherwise outline.
  - `KeyValues`: the `.kv` look.
  - `MetricTile`.
  - `FoldedEntries`: open items up to 4 and done items up to 2, plus "Show full history (N more)" / "Show less".
- Modify: `ThingPageText.swift`:
  - Add `back(_ below: PageBelow?) -> String`: "Memory" when nil, else `kind(below.kind, space: below.space)`.
  - Add `kindSymbol(_ kind: String) -> String`: project `folder`, product `shippingbox`, activity `repeat`, team `person.3`, competitor `scope`, person `person`, customer `building.2`, partner `person.2`, anything else `circle.grid.2x2`.
  - Add `learnedCount(_:)`: "once" or "N times".
  - Remove `dueCounts`.
- Modify: `MemoryScreen.swift` and `MemoryPage.swift`. `MemoryActions` gains `ask: (String) -> Void`, which `MemoryPage.init` takes. `MemoryScreen` passes `state.below` and `actions.ask` to `ThingPageScreen`.
- Modify: `mobile/iosApp/Features/Chat/ChatPage.swift`. Add `struct ChatAsk: Equatable { let id = UUID(); let about: String }`; the Chat feature owns the name. `ChatPage` takes `ask: ChatAsk?` and `asked: () -> Void`. `ChatActions` gains `ask: (String) -> Void` (`holder.ask`). `ChatNavigation` applies a pending ask both `.onAppear` and `.onChange(of: ask?.id)`, closes the history, then calls `asked()`.
- Modify: `mobile/iosApp/App/RootView.swift`. Add `@State private var ask: ChatAsk?`. MemoryPage's `ask` sets `ask = ChatAsk(about: name)` and `selected = .chat`. ChatPage gets `ask: ask, asked: { ask = nil }`.
- Test: `mobile/iosApp/Tests/MemoryTextTests.swift`, `mobile/iosApp/UITests/MovingBetweenPagesTests.swift`

Page order, top to bottom:

1. Back bar "‹ <back title>".
1. Hero: lead, name at `TextSize.greeting` bold, status badge (Task 4 tones) and the `changed` words, the "Time tracker: …" line when tracked, then a tonal small "Ask Construct" button with `sparkles` that calls `ask(page.name)`.
1. Summary card (`note.text`): the summary, then `KeyValues(page.rows)`.
1. The Time tracker cards, as now but drawn as `ThingCard`.
1. Latest decisions (`checkmark.circle`).
1. Next actions (`checklist`), Promises (`hand.raised`), Follow-ups (`arrowshape.turn.up.left`), each through `FoldedEntries` with `DueBadge`.
1. A "METRICS" `SectionLabel` and a 2-column grid of `MetricTile`.
1. Open questions (`questionmark.circle`): answered ones as done, with "Answered: …", and "asked <day>" in the meta line.
1. Who is working on what (`person.2`), with a success "Now" badge with a dot as its action. Each row is a small lead, the name in `.linkForeground`, what they do under it, and a chevron.
1. Related (`link`): small lead, name, neutral kind badge, chevron.
1. Learned from (`cylinder.split.1x2`): a lettered mark, the tool, and `learnedCount` trailing.

There is no "N overdue" line; the tab badge carries it (Task 6).

- [ ] **Step 1: Write the failing tests.**
  - In `MemoryTextTests`: `ThingPageText.back(nil) == "Memory"`, `back(PageBelow(kind: "project", space: .work)) == "Project"`, `back(PageBelow(kind: "person", space: .personal)) == "Person"`, `learnedCount` for 1 and 3, and `kindSymbol("partner") == "person.2"`.
  - In `MovingBetweenPagesTests`: `testAskConstructOpensAChatAboutTheThing`. Launch with sample data, tap the Memory tab, tap the first card of `memory-rows`, tap "Ask Construct", then assert the Chat tab is selected and the composer's value is `About “<that card's name>”: `. Find the composer's accessibility identifier in `Features/Chat` before writing the query; add one if it has none.
- [ ] **Step 2: Implement** the files above.
- [ ] **Step 3: Verify.** Run `./iosApp/check.sh`. Then run `xcodebuild … test -only-testing:ConstructTests/MemoryTextTests -only-testing:ConstructUITests/MovingBetweenPagesTests`. Expected: clean, then `** TEST SUCCEEDED **`.
- [ ] **Step 4: Commit.** `feat(mobile): draw a thing's page on iPhone as in the new design and ask Construct about it`

### Task 6: iPhone Memory tab counts what is overdue

**Files:**

- Modify: `mobile/iosApp/App/RootView.swift`. Keep `@StateObject private var memory: MemoryModel`, built like `glasshouse`, and pass it to `MemoryPage`.

- Modify: `mobile/iosApp/Features/Memory/MemoryPage.swift`. `MemoryPage` takes the shell's `MemoryModel` instead of building one, so the shell can read `memory.state.value.overdue`.

- Modify: `mobile/iosApp/App/AppFrame.swift`. Add `badges: [Page: Int]`. On `tabItem`, apply `.badge(count)` when the count is above 0. Memory gets `memory.state.value.overdue`.

- Test: `mobile/iosApp/UITests/MovingBetweenPagesTests.swift`

- [ ] **Step 1: Write the test** `testTheMemoryTabCountsWhatIsOverdue`, only if the sample copy has an overdue item. Check `CopyStore.seedWithSampleData` first; if it has none, skip the test and say so in the report.

- [ ] **Step 2: Implement** the file changes above.

- [ ] **Step 3: Verify.** Run `xcodebuild … test -only-testing:ConstructUITests/MovingBetweenPagesTests`. Expected: `** TEST SUCCEEDED **`. Then run the app, open Memory and a thing, and take a light and a dark screenshot (`xcrun simctl io booted screenshot`). Compare them with the design page side by side; list any difference in the report.

- [ ] **Step 4: Commit.** `feat(mobile): count what is overdue on the iPhone Memory tab`

### Task 7: Android Memory list as in the design

**Files:**

- Modify: `mobile/feature/memory/src/androidMain/kotlin/cf/construct/mobile/feature/memory/MemoryScreen.kt`. Remove `onSpace` and the `Segmented` control. Add `onOpenSettings: () -> Unit` and the "Choose what it reads" link after the learns-from note.

- Modify: `MemoryText.kt`. `tabLabel(kind)` and `sectionLabel(kind, count)` with no space, with the same mapping as Task 4.

- Modify: `MemoryParts.kt`. `statusTone("Abandoned") = Tone.Neutral`; a badge has a dot only when its tone is not Neutral. Add tool marks at the end of the people row of `ThingCard`.

- Modify: `mobile/androidApp/src/main/kotlin/cf/construct/mobile/android/ChatRoute.kt`. `otherPage` becomes `@Composable (Page, openComputer: () -> Unit, openPage: (Page) -> Unit) -> Unit`. `openPage` sets `selected`.

- Modify: `MainActivity.kt`. Memory gets `onOpenSettings = { openPage(Page.Settings) }` and no `onSpace`.

- Test: `mobile/feature/memory/src/androidHostTest/.../MemoryTextTest.kt`, `mobile/androidApp/src/androidTest/kotlin/cf/construct/mobile/android/MemoryPageTest.kt` (its `MemoryScreen(...)` call)

- [ ] **Step 1: Update `MemoryTextTest`** with the asserts of Task 4 Step 1, in Kotlin, and add `statusTone("Abandoned") == Tone.Neutral`.

- [ ] **Step 2: Run** `./gradlew :feature:memory:testAndroidHostTest`. Expected: FAIL.

- [ ] **Step 3: Implement** the file changes above.

- [ ] **Step 4: Run** `./gradlew :feature:memory:testAndroidHostTest :androidApp:compileDebugAndroidTestKotlin`. Expected: PASS.

- [ ] **Step 5: Commit.** `feat(mobile): draw the Android Memory list as in the new design`

### Task 8: Android thing page: what the design adds, with Ask Construct

**Files:**

- Modify: `.../memory/ThingPageScreen.kt`:

  - `ThingPageScreen` gains `onAsk: (String) -> Unit`.
  - The hero gains a tonal small "Ask Construct" button and loses the `dueCountsText` line.
  - Each `TitledCard` gets a muted icon `lead`, with the Task 5 meanings, from `DesignIcons` or Material icons.
  - The metrics get a "Metrics" section label.
  - "Who is working on what" gets a success "Now" badge with a dot as its `action`.
  - Learned-from rows get a lettered mark lead.
  - Leads use `page.mark` / `related.mark` / `person.mark` instead of recomputing from the name.

- Modify: `MemoryScreen.kt`. It gains `onAsk` and passes it on.

- Modify: `ThingPageText.kt`. Remove `dueCountsText`.

- Modify: `mobile/androidApp/src/main/kotlin/cf/construct/mobile/android/MainActivity.kt`. Memory gets `onAsk = { chat.holder.ask(it); openPage(Page.Chat) }`.

- Test: `ThingPageTextTest.kt`, `mobile/androidApp/src/androidTest/kotlin/cf/construct/mobile/android/MemoryPageTest.kt`

- [ ] **Step 1: Write the tests.** Remove the `dueCountsText` asserts from `ThingPageTextTest`. Add `askConstructCallsBackWithTheThingsName` to `MemoryPageTest`: open a thing's page, tap "Ask Construct", and assert `onAsk` got the thing's name.

- [ ] **Step 2: Implement** the file changes above.

- [ ] **Step 3: Verify.** Run `./gradlew :feature:memory:testAndroidHostTest :androidApp:assembleDebug`. Expected: PASS. Then run `./gradlew :androidApp:connectedDebugAndroidTest` with a running emulator. Expected: PASS.

- [ ] **Step 4: Commit.** `feat(mobile): add Ask Construct and the design's card heads to a thing's page on Android`

### Task 9: Android Memory tab counts what is overdue

**Files:**

- Modify: `mobile/androidApp/src/main/kotlin/cf/construct/mobile/android/AppFrame.kt`. Add `badges: Map<Page, Int>`. A count above 0 wraps the tab icon in a `BadgedBox` with a `Badge { Text(count) }`.

- Modify: `ChatRoute.kt` and `MainActivity.kt`. Pass `mapOf(Page.Memory to state.overdue)` to the frame.

- [ ] **Step 1: Implement** the file changes above.

- [ ] **Step 2: Verify.** Run `./gradlew :androidApp:assembleDebug`. Expected: PASS. Then install on the emulator, take a light and a dark screenshot of Memory and a thing page, and compare them with the design.

- [ ] **Step 3: Commit.** `feat(mobile): count what is overdue on the Android Memory tab`

### Task 10: Docs and the whole check

**Files:**

- Modify: `mobile/README.md`. Rewrite the `feature/memory` row of the Layout table: every kind in one list, Colleagues and People apart, the tools on each card, and Ask Construct. Also fix the paragraph on the Memory holder (`chooseKind`, no space).

- [ ] **Step 1: Update the README.**

- [ ] **Step 2: Run everything CI runs.** Run `cd mobile && ./gradlew check` and `./iosApp/check.sh`, then the full `xcodebuild … test`. Expected: all green. Report each command's result verbatim, including any that could not run.

- [ ] **Step 3: Commit.** `docs(mobile): describe the Memory tab of the new design`
