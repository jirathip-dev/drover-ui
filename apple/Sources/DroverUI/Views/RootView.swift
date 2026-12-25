// Adaptive iPhone (`TabView`) & iPad/Mac (`NavigationSplitView`) root shell with Liquid Glass styling.
import DroverFFI
import SwiftUI

/// Entry view for the Drover Apple app.
public struct RootView: View {
    @Bindable public var model: BoardModel
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.scenePhase) private var scenePhase

    public init(model: BoardModel) {
        self.model = model
    }

    @Environment(\.colorScheme) private var systemScheme

    private var look: Look {
        model.preferences.followSystem ? Look(scheme: systemScheme == .dark ? .cleanDark : .cleanLight) : model.look
    }

    public var body: some View {
        ZStack(alignment: .top) {
            Group {
                if horizontalSizeClass == .regular {
                    regularLayout
                } else {
                    compactLayout
                }
            }
            .environment(\.look, look)
            .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
            .tint(look.palette.lead)

            if let notice = model.toast {
                ToastBanner(notice: notice) { model.dismissToast() }
                    .environment(\.look, look)
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.easeInOut(duration: 0.2), value: model.toast)
        .boardSheet(item: $model.selectedQueueItem, model: model) { item in
            IssueDetailSheet(entry: item, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(item: $model.selectedLane, model: model) { lane in
            LaneDetailSheet(lane: lane, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(item: $model.selectedEvent, model: model) { event in
            EventDetailSheet(event: event, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showJobs, model: model) {
            JobsSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showRequests, model: model) {
            RequestsSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showBacklog, model: model) {
            BacklogSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showNewIssue, model: model) {
            NewIssueSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showLimits, model: model) {
            LimitsSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showSetup, model: model) {
            SetupSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showSettings, model: model) {
            SettingsSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .boardSheet(isPresented: $model.showServerSetup, model: model) {
            ServerSetupSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .environment(\.look, look)
        .modifier(HapticFeedback(haptics: model.haptics))
        .task { await model.start() }
        .onOpenURL { model.open(url: $0) }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active, model.service != nil {
                Task { await model.start() }
            } else if phase == .background {
                model.leaveScreen()
            }
        }
    }

    private var tabSelection: Binding<BoardTab> { model.haptics.binding($model.selectedTab, plays: .tabChanged) }

    // MARK: - iPhone Compact Tab Layout

    private var compactLayout: some View {
        TabView(selection: tabSelection) {
            tabNavigation(.fleet) { FleetView(model: model) }
                .tabItem { Label(BoardTab.fleet.title, systemImage: BoardTab.fleet.icon) }
                .tag(BoardTab.fleet)

            tabNavigation(.queue) { QueueView(model: model) }
                .tabItem { Label(BoardTab.queue.title, systemImage: BoardTab.queue.icon) }
                .badge(model.allOpenAsksCount)
                .tag(BoardTab.queue)

            tabNavigation(.events) { EventsView(model: model) }
                .tabItem { Label(BoardTab.events.title, systemImage: BoardTab.events.icon) }
                .tag(BoardTab.events)

            tabNavigation(.lanes) { LanesView(model: model) }
                .tabItem { Label(BoardTab.lanes.title, systemImage: BoardTab.lanes.icon) }
                .badge(model.liveLaneCount)
                .tag(BoardTab.lanes)
        }
        #if os(iOS)
            .tabBarMinimizeBehavior(.onScrollDown)
        #endif
    }

    private func tabNavigation<Content: View>(_ tab: BoardTab, @ViewBuilder content: () -> Content) -> some View {
        NavigationStack {
            content()
                .navigationTitle(tab.title)
                #if os(iOS)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar(removing: .title)
                #endif
                .toolbar {
                    #if os(iOS)
                        ToolbarItem(placement: .topBarLeading) {
                            Text(tab.title)
                                .font(.title2.weight(.bold))
                                .fixedSize()
                                .accessibilityAddTraits(.isHeader)
                        }
                        .sharedBackgroundVisibility(.hidden)
                    #endif
                    boardToolbar
                }
        }
    }

    // MARK: - iPad / Mac Regular Split Layout

    private var regularLayout: some View {
        NavigationSplitView {
            List {
                Section("Board") {
                    ForEach(BoardTab.allCases) { tab in
                        Button {
                            tabSelection.wrappedValue = tab
                        } label: {
                            HStack {
                                Label(tab.title, systemImage: tab.icon)
                                    .foregroundStyle(
                                        model.selectedTab == tab ? look.palette.lead : look.palette.foreground
                                    )
                                Spacer()
                                if let count = sidebarBadge(for: tab), count > 0 {
                                    TagBadge(text: "\(count)", tone: tab == .queue ? .need : .accent)
                                }
                            }
                        }
                        .buttonStyle(.plain)
                    }
                }

                Section("System") {
                    Button { model.showLimits = true } label: {
                        Label("Fleet status", systemImage: "gauge.with.dots.needle.67percent")
                    }
                    Button { model.showSetup = true } label: {
                        Label("Setup & Gaps", systemImage: "checkmark.shield")
                    }
                    Button { model.showSettings = true } label: {
                        Label("Settings", systemImage: "gearshape")
                    }
                }
            }
            .navigationTitle("Fleet")
        } detail: {
            NavigationStack {
                activeTabContent
                    .navigationTitle(model.selectedTab.title)
                    #if os(iOS)
                        .navigationBarTitleDisplayMode(.inline)
                    #endif
                    .toolbar { boardToolbar }
            }
        }
    }

    @ViewBuilder
    private var activeTabContent: some View {
        switch model.selectedTab {
        case .fleet: FleetView(model: model)
        case .queue: QueueView(model: model)
        case .events: EventsView(model: model)
        case .lanes: LanesView(model: model)
        }
    }

    private func sidebarBadge(for tab: BoardTab) -> Int? {
        switch tab {
        case .queue: model.allOpenAsksCount
        case .lanes: model.liveLaneCount
        case .fleet, .events: nil
        }
    }

    @ToolbarContentBuilder
    private var boardToolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button { model.showLimits = true } label: {
                ConnectionBadge(state: model.boardState.connection, stale: model.boardState.stale, isDemo: model.isDemoMode)
            }
            .accessibilityHint("Open fleet status")
            Button { model.showRequests = true } label: {
                HStack(spacing: 4) {
                    Image(systemName: "exclamationmark.bubble")
                    Text("\(model.allOpenAsksCount)").font(.subheadline.weight(.medium))
                }
                .foregroundStyle(model.allOpenAsksCount > 0 ? look.palette.need : look.palette.mute)
            }
            .accessibilityLabel("Needs you · \(model.allOpenAsksCount)")
            if horizontalSizeClass == .regular {
                Button("Refresh", systemImage: "arrow.clockwise") { Task { await model.refresh() } }
                    .labelStyle(.iconOnly).disabled(model.isRefreshing)
            }
            if model.push.canWatch, !model.isDemoMode {
                PinWatchButton(model: model)
            }
            if model.requiredSetupGaps > 0 {
                Button("Setup · \(model.requiredSetupGaps) required", systemImage: FfiIcon.setup.symbol) {
                    model.showSetup = true
                }.labelStyle(.iconOnly).foregroundStyle(look.palette.red)
            }
            Button("Settings", systemImage: "gearshape") { model.showSettings = true }
                .labelStyle(.iconOnly)
        }
    }
}

/// Pins the fleet's Live Activity to the Lock Screen, or removes it.
private struct PinWatchButton: View {
    @Environment(\.look) private var look
    let model: BoardModel

    var body: some View {
        let pinned = model.push.isPinned
        Button(pinned ? "Unpin Watch" : "Pin Watch", systemImage: pinned ? "pin.fill" : "pin") {
            model.togglePinnedWatch()
        }
        .labelStyle(.iconOnly)
        .foregroundStyle(pinned ? look.palette.link : look.palette.mute)
        .disabled(!pinned && model.share.latest == nil)
        .onChange(of: model.push.watchNote) { _, note in
            if let note { model.showToast(note, tone: .bad) }
        }
    }
}
