import ConstructShared
import SwiftUI

/// Builds the holder of the Time tracker page and shows `TimeTrackerScreen` with its state. The page reads only the
/// copy on the phone, so it works with the computer off and changes nothing on the computer; a sync that changes the
/// copy shows by itself, and one that only brings it up to date (`lastSynced` changes) reads the time again.
struct TimeTrackerPage: View {
    @StateObject private var model: TimeTrackerModel
    private let lastSynced: String?
    private let extras: TrackerExtras?

    init(construct: Construct, record: @escaping () -> SyncRecord, lastSynced: String?, extras: TrackerExtras?) {
        _model = StateObject(wrappedValue: TimeTrackerModel(construct: construct, record: record))
        self.lastSynced = lastSynced
        self.extras = extras
    }

    var body: some View {
        TimeTrackerScreen(state: model.state, actions: model.actions, extras: extras)
            .onAppear(perform: model.refresh)
            .onChange(of: lastSynced) { _ in model.refresh() }
    }
}

/// What the person can do on the page, so that the screen needs no state holder.
struct TimeTrackerActions {
    let showSpan: (TrackerSpan) -> Void
    let showBy: (SpentBy) -> Void
    let openRow: (String) -> Void
    let openTask: (TrackerTask) -> Void
    let closeSessions: () -> Void
    let previous: () -> Void
    let next: () -> Void
    let showToday: () -> Void
    let pick: (TrackerDay) -> Void
}

/// Owns the holder and the scope its reads run in, and closes the scope with the page.
@MainActor
final class TimeTrackerModel: ObservableObject {
    let state: FlowState<TimeTrackerState>
    private let holder: TimeTrackerHolder
    private let scope = UiScope()

    init(construct: Construct, record: @escaping () -> SyncRecord) {
        holder = TimeTrackerHolder(construct: construct, record: record, scope: scope)
        state = FlowState(holder.state)
    }

    var actions: TimeTrackerActions {
        TimeTrackerActions(
            showSpan: holder.showSpan,
            showBy: holder.showBy,
            openRow: holder.openRow,
            openTask: holder.openTask,
            closeSessions: holder.closeSessions,
            previous: holder.previous,
            next: holder.next,
            showToday: holder.showToday,
            pick: holder.pick
        )
    }

    func refresh() {
        holder.refresh()
    }

    deinit {
        scope.close()
    }
}
