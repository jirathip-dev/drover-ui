// Sheet presentation for the board: every sheet draws the current notice above its own content.
import SwiftUI

/// Places the current notice above presented content, because the board's own banner sits underneath every sheet.
struct SheetNotice: ViewModifier {
    let model: BoardModel

    func body(content: Content) -> some View {
        VStack(spacing: 0) {
            if let notice = model.toast {
                ToastBanner(notice: notice) { model.dismissToast() }
                    .padding(.horizontal, Metrics.sheet)
                    .padding(.top, Metrics.sheet)
                    .padding(.bottom, Metrics.inline)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
            content
        }
        .background(Backdrop())
        .animation(.easeInOut(duration: 0.2), value: model.toast)
    }
}

extension View {
    func boardSheet<Item: Identifiable, Sheet: View>(
        item: Binding<Item?>, model: BoardModel, @ViewBuilder content: @escaping (Item) -> Sheet
    ) -> some View {
        sheet(item: item) { content($0).modifier(SheetNotice(model: model)) }
    }

    func boardSheet<Sheet: View>(
        isPresented: Binding<Bool>, model: BoardModel, @ViewBuilder content: @escaping () -> Sheet
    ) -> some View {
        sheet(isPresented: isPresented) { content().modifier(SheetNotice(model: model)) }
    }
}
