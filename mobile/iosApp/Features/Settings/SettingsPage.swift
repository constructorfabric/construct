import ConstructShared
import SwiftUI

struct SettingsPage<Computer: View>: View {
    @StateObject private var model: SettingsModel
    let status: ComputerStatus
    let extras: SettingsExtras?
    let computer: Computer

    init(
        settings: ModelSettingsStore,
        extras: SettingsExtras?,
        status: ComputerStatus,
        onCommit: @escaping () -> Void,
        @ViewBuilder computer: () -> Computer
    ) {
        _model = StateObject(wrappedValue: SettingsModel(settings: settings, onCommit: onCommit))
        self.status = status
        self.extras = extras
        self.computer = computer()
    }

    var body: some View {
        SettingsScreen(state: model.state, actions: model.actions, status: status, extras: extras, computer: computer)
    }
}

@MainActor
final class SettingsModel: ObservableObject {
    let state: FlowState<SettingsState>
    private let holder: SettingsHolder
    private let scope = UiScope()

    init(settings: ModelSettingsStore, onCommit: @escaping () -> Void) {
        holder = SettingsHolder(
            store: settings,
            core: ChatCoreKt.nativeChatCore(),
            scope: scope,
            io: BackgroundKt.backgroundDispatcher(),
            onCommit: onCommit
        )
        state = FlowState(holder.state)
    }

    var actions: SettingsActions {
        SettingsActions(
            text: { [holder] field in
                let now = holder.state.value
                return switch field {
                case .address: now.address
                case .modelName: now.model
                case .key: now.keyEntry
                }
            },
            edit: { [holder] field, value in holder.change(field: field, value: value) },
            save: { [holder] in holder.save() },
            test: { [holder] in holder.test() },
            remove: { [holder] in holder.removeKey() },
            reload: { [holder] in holder.load() }
        )
    }

    deinit {
        scope.close()
    }
}
