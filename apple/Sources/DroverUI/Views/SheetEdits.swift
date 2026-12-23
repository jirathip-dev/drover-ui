import SwiftUI
#if os(iOS)
import UIKit
#endif

struct SheetExit: Equatable {
    enum Step: Equatable { case stay, confirm, dismiss }

    var dirty: Bool
    var pending: Bool
    var required = false
    var cancellable = false

    var locked: Bool { pending && !cancellable }
    var showsButton: Bool { !required || (pending && cancellable) }
    var blocksSwipe: Bool { required || dirty || locked }
    var step: Step {
        if locked || required { return .stay }
        return dirty ? .confirm : .dismiss
    }
}

struct SheetEdits: ViewModifier {
    @Environment(\.dismiss) private var dismiss
    @State private var confirm = false
    var dirty: Bool
    var pending: Bool
    var label = "Cancel"
    var required = false
    var cancelPending: (() -> Void)?
    var model: BoardModel?

    private var exit: SheetExit {
        SheetExit(dirty: dirty, pending: pending, required: required, cancellable: cancelPending != nil)
    }

    private func leave() {
        let step = exit.step
        if pending { cancelPending?() }
        switch step {
        case .stay: break
        case .confirm: confirm = true
        case .dismiss: dismiss()
        }
    }

    func body(content: Content) -> some View {
        content
            .interactiveDismissDisabled(exit.blocksSwipe)
            .onChange(of: dirty || pending, initial: true) { _, editing in model?.hasUnsavedEdits = editing }
            .onDisappear { model?.hasUnsavedEdits = false }
            .toolbar {
                if exit.showsButton {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(label, action: leave)
                            .keyboardShortcut(.cancelAction)
                            .disabled(exit.locked)
                    }
                }
            }
            #if os(iOS)
            .background {
                if exit.step == .confirm {
                    DismissAttempt(attempt: leave).frame(width: 0, height: 0)
                }
            }
            #endif
            .confirmationDialog("Discard unsaved changes?", isPresented: $confirm, titleVisibility: .visible) {
                Button("Discard", role: .destructive) { if exit.step != .stay { dismiss() } }
                Button("Keep editing", role: .cancel) {}
            }
    }
}

#if os(iOS)
private struct DismissAttempt: UIViewControllerRepresentable {
    let attempt: () -> Void

    func makeUIViewController(context: Context) -> Observer { Observer() }
    func updateUIViewController(_ controller: Observer, context: Context) {
        controller.attempt = attempt
        controller.install()
    }
    static func dismantleUIViewController(_ controller: Observer, coordinator: ()) {
        controller.restore()
    }

    final class Observer: UIViewController, UIAdaptivePresentationControllerDelegate {
        var attempt: (() -> Void)?
        private weak var presentation: UIPresentationController?
        private weak var previous: (any UIAdaptivePresentationControllerDelegate)?

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            install()
        }

        func install() {
            guard viewIfLoaded?.window != nil else { return }
            var host = parent
            while host?.parent != nil { host = host?.parent }
            guard let sheet = host?.presentationController, sheet.delegate !== self else { return }
            presentation = sheet
            previous = sheet.delegate
            sheet.delegate = self
        }

        func restore() {
            if presentation?.delegate === self { presentation?.delegate = previous }
        }

        func presentationControllerShouldDismiss(_ presentationController: UIPresentationController) -> Bool { false }
        func presentationControllerDidAttemptToDismiss(_ presentationController: UIPresentationController) { attempt?() }
        func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
            previous?.presentationControllerDidDismiss?(presentationController)
        }
    }
}
#endif
