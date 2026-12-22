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
        .sheet(item: $model.selectedQueueItem) { item in
            IssueDetailSheet(entry: item, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(item: $model.selectedLane) { lane in
            LaneDetailSheet(lane: lane, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(item: $model.selectedEvent) { event in
            EventDetailSheet(event: event, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(item: $model.selectedJob) { job in
            JobDetailSheet(job: job, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(item: $model.selectedAskImage) { selection in
            AskLightboxSheet(selection: selection, model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(isPresented: $model.showBacklog) {
            BacklogSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(isPresented: $model.showNewIssue) {
            NewIssueSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(isPresented: $model.showLimits) {
            LimitsSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(isPresented: $model.showSetup) {
            SetupSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(isPresented: $model.showSettings) {
            SettingsSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
        }
        .sheet(isPresented: $model.showServerSetup) {
            ServerSetupSheet(model: model)
                .environment(\.look, look)
                .preferredColorScheme(model.preferences.followSystem ? nil : look.preferredColorScheme)
                .interactiveDismissDisabled(model.service == nil)
        }
        .task { await model.start() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active, model.service != nil {
                Task { await model.start() }
            }
        }
    }

    // MARK: - iPhone Compact Tab Layout

    private var compactLayout: some View {
        TabView(selection: $model.selectedTab) {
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

            tabNavigation(.ops) { OpsView(model: model) }
                .tabItem { Label(BoardTab.ops.title, systemImage: BoardTab.ops.icon) }
                .badge(model.requiredSetupGaps)
                .tag(BoardTab.ops)
        }
    }

    private func tabNavigation<Content: View>(_ tab: BoardTab, @ViewBuilder content: () -> Content) -> some View {
        NavigationStack {
            content()
                .navigationTitle(tab.title)
                #if os(iOS)
                    .navigationBarTitleDisplayMode(.inline)
                #endif
                .toolbar { boardToolbar }
        }
    }

    // MARK: - iPad / Mac Regular Split Layout

    private var regularLayout: some View {
        NavigationSplitView {
            List {
                Section("Board") {
                    ForEach(BoardTab.allCases) { tab in
                        Button {
                            model.selectedTab = tab
                        } label: {
                            HStack {
                                Label(tab.title, systemImage: tab.icon)
                                    .foregroundStyle(
                                        model.selectedTab == tab ? look.palette.lead : look.palette.foreground
                                    )
                                Spacer()
                                if let count = sidebarBadge(for: tab), count > 0 {
                                    TagBadge(text: "\(count)", tone: tab == .queue ? .warn : .accent)
                                }
                            }
                        }
                        .buttonStyle(.plain)
                    }
                }

                if !model.repos.isEmpty {
                    Section("Repositories") {
                        Button {
                            model.selectedRepo = nil
                        } label: {
                            HStack {
                                Text("All Repos")
                                    .foregroundStyle(model.selectedRepo == nil ? look.palette.lead : look.palette.foreground)
                                Spacer()
                                Text("\(model.snapshot.queue.count)").mono(11).foregroundStyle(look.palette.mute)
                            }
                        }
                        .buttonStyle(.plain)

                        ForEach(model.repos) { repo in
                            Button {
                                model.selectedRepo = model.selectedRepo == repo.name ? nil : repo.name
                            } label: {
                                HStack {
                                    Text(repo.name)
                                        .foregroundStyle(
                                            model.selectedRepo == repo.name ? look.palette.lead : look.palette.foreground
                                        )
                                    if repo.paused {
                                        Image(systemName: "pause.circle.fill")
                                            .font(.system(size: 11))
                                            .foregroundStyle(look.palette.amber)
                                    }
                                    Spacer()
                                    Text("\(model.queuedCount(for: repo.name))")
                                        .mono(11)
                                        .foregroundStyle(look.palette.mute)
                                }
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }

                Section("System") {
                    Button { model.showLimits = true } label: {
                        Label("Limits & usage", systemImage: "gauge.with.dots.needle.67percent")
                    }
                    Button { model.showSetup = true } label: {
                        Label("Setup & Gaps", systemImage: "checkmark.shield")
                    }
                    Button { model.showSettings = true } label: {
                        Label("Settings", systemImage: "gearshape")
                    }
                }
            }
            .navigationTitle("drover")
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
        case .queue: QueueView(model: model)
        case .events: EventsView(model: model)
        case .lanes: LanesView(model: model)
        case .ops: OpsView(model: model)
        }
    }

    private func sidebarBadge(for tab: BoardTab) -> Int? {
        switch tab {
        case .queue: model.allOpenAsksCount
        case .lanes: model.liveLaneCount
        case .ops: model.requiredSetupGaps
        case .events: nil
        }
    }

    @ToolbarContentBuilder
    private var boardToolbar: some ToolbarContent {
        ToolbarItem(placement: .automatic) {
            ConnectionBadge(
                state: model.boardState.connection,
                stale: model.boardState.stale,
                isDemo: model.isDemoMode
            )
        }
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                Task { await model.refresh() }
            } label: {
                if model.isRefreshing {
                    ProgressView().controlSize(.small)
                } else {
                    Image(systemName: "arrow.clockwise")
                }
            }
            .accessibilityLabel("Refresh board")

            Button { model.showLimits = true } label: {
                Image(systemName: "gauge.with.dots.needle.67percent")
            }
            .accessibilityLabel("Limits & usage")

            Button { model.showSettings = true } label: {
                Image(systemName: "gearshape")
            }
            .accessibilityLabel("Settings")
        }
    }
}
