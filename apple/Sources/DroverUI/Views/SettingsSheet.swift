// Settings sheet (Push Alerts & Limits at top, collapsed 16 colour schemes) + Server connection sheet.
import DroverFFI
import SwiftUI

internal struct SettingsSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel
    @State private var schemesExpanded = false

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    pushAlertsCard
                    if model.push.canWatch { lockScreenCard }
                    if model.petSettings != nil { petsCard }
                    limitsAndSetupCard
                    connectionCard
                    appearanceCard
                }
                .padding(16)
            }
            .background(Backdrop())
            .navigationTitle("Settings")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    private var pushAlertsCard: some View {
        let notif = model.notifications
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Device alerts")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                Spacer()
                TagBadge(
                    text: notif.permission.label,
                    tone: notif.permission.isGranted ? .good : (notif.permission == .denied ? .bad : .neutral)
                )
            }

            Toggle(isOn: Binding(
                get: { model.preferences.alerts.enabled && notif.permission.isGranted },
                set: { on in Task { await model.setAlerts(on) } }
            )) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Enable Device Notifications")
                        .ui(14, .semibold, look)
                        .foregroundStyle(look.palette.foreground)
                    Text("Show alerts while Drover is open for owner asks, rate limits, and failed checks")
                        .ui(12, .regular, look)
                        .foregroundStyle(look.palette.mute)
                }
            }
            .tint(look.palette.green)

            if model.preferences.alerts.enabled {
                Divider().overlay(look.palette.line)
                alertToggle("Owner Asks (Needs You)", keyPath: \.ownerAsks)
                alertToggle("Quota Rate-Limits", keyPath: \.rateLimits)
                alertToggle("Check / Gate Failures", keyPath: \.checkFailures)
                alertToggle("Merged Pull Requests", keyPath: \.merges)

                HStack {
                    Button("Send Test Alert") {
                        Task { await notif.sendTestNotification() }
                    }
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(look.palette.link)
                    .buttonStyle(.plain)
                    Spacer()
                }
            }

            if model.push.supported {
                HStack {
                    Text("Alerts while closed")
                        .ui(13, .regular, look)
                    Spacer()
                    Text(model.push.status.note)
                        .ui(12, .medium, look)
                        .foregroundStyle(model.push.status.on ? look.palette.green : look.palette.mute)
                        .multilineTextAlignment(.trailing)
                }
                .accessibilityElement(children: .combine)
            }

            if let note = notif.lastStatusNote {
                Text(note)
                    .mono(11)
                    .foregroundStyle(look.palette.mute)
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private func alertToggle(_ label: String, keyPath: WritableKeyPath<AlertSettings, Bool>) -> some View {
        Toggle(label, isOn: Binding(
            get: { model.preferences.alerts[keyPath: keyPath] },
            set: { model.preferences.alerts[keyPath: keyPath] = $0 }
        ))
        .ui(13, .regular, look)
        .tint(look.palette.lead)
    }

    private var lockScreenCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Toggle(isOn: Binding(
                get: { model.push.isPinned },
                set: { model.showFleetOnLockScreen($0) }
            )) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Show fleet on Lock Screen")
                        .ui(14, .semibold, look)
                        .foregroundStyle(look.palette.foreground)
                    Text("Keeps working lanes and what needs you on the Lock Screen and in the Dynamic Island.")
                        .ui(12, .regular, look)
                        .foregroundStyle(look.palette.mute)
                }
            }
            .tint(look.palette.green)
            .disabled(!model.canSwitchWatch)

            if let note = model.watchNote {
                Text(note)
                    .ui(12, .medium, look)
                    .foregroundStyle(look.palette.foreground)
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private var petsCard: some View {
        NavigationLink {
            PetsView(model: model)
        } label: {
            HStack(spacing: 10) {
                Image(systemName: "pawprint").foregroundStyle(look.palette.link)
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: BoardModel.petWords.title).ui(14, .semibold, look).foregroundStyle(look.palette.foreground)
                    Text(verbatim: BoardModel.petWords.agentsTitle).ui(12, .regular, look).foregroundStyle(look.palette.mute)
                }
                Spacer()
                Image(systemName: "chevron.right").font(.system(size: 11, weight: .bold)).foregroundStyle(look.palette.mute)
            }
            .padding(14)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .panelCard(look, radius: 14)
    }

    private var limitsAndSetupCard: some View {
        VStack(spacing: 0) {
            Button {
                dismiss()
                model.showLimits = true
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "gauge.with.dots.needle.67percent")
                        .foregroundStyle(look.palette.link)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Limits & usage")
                            .ui(14, .semibold, look)
                            .foregroundStyle(look.palette.foreground)
                        Text(quotaSummaryText)
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                            .lineLimit(1)
                    }
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(look.palette.mute)
                }
                .padding(14)
            }
            .buttonStyle(.plain)

            Divider().overlay(look.palette.line)

            let readiness = model.setupReadiness
            Button {
                dismiss()
                model.showSetup = true
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: readiness.iconName)
                        .foregroundStyle(setupColor(for: readiness))
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Setup & Readiness Gaps")
                            .ui(14, .semibold, look)
                            .foregroundStyle(look.palette.foreground)
                        Text(readiness.shortSummary)
                            .mono(11)
                            .foregroundStyle(look.palette.mute)
                    }
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.system(size: 11, weight: .bold))
                        .foregroundStyle(look.palette.mute)
                }
                .padding(14)
            }
            .buttonStyle(.plain)
        }
        .panelCard(look, radius: 14)
    }

    private func setupColor(for readiness: SetupReadiness) -> Color {
        switch readiness {
        case .unavailable, .unscanned:
            look.palette.mute
        case .partial:
            look.palette.link
        case .ready:
            look.palette.green
        case .gaps(_, let required):
            required > 0 ? look.palette.red : look.palette.mute
        }
    }

    private var quotaSummaryText: String {
        guard let groups = model.snapshot.status?.accounts, !groups.isEmpty else {
            return "Inspect Shed accounts & heavy build slots"
        }
        return groups.map { g in
            let lead = g.accounts.first(where: { $0.name == g.active }) ?? g.accounts.first
            return "\(g.provider) \(lead?.leftPct.map { "\($0)%" } ?? "—")"
        }.joined(separator: " · ")
    }

    private var connectionCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Server & cache")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)
                Spacer()
                ConnectionBadge(
                    state: model.boardState.connection,
                    stale: model.boardState.stale,
                    isDemo: model.isDemoMode
                )
            }

            Text(model.serverURL ?? "Not connected")
                .mono(12)
                .foregroundStyle(look.palette.foreground)
                .textSelection(.enabled)

            Text("drover-ffi v\(ffiVersion()) · reconnects \(model.boardState.sseReconnects)")
                .mono(11)
                .foregroundStyle(look.palette.mute)

            HStack(spacing: 8) {
                Button("Configure Server") {
                    dismiss()
                    model.showServerSetup = true
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.link)
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .panelCard(look, radius: 8)
                .buttonStyle(.plain)

                Button("Clear Cache") {
                    model.clearOfflineCache()
                }
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(look.palette.foreground)
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .panelCard(look, radius: 8)
                .buttonStyle(.plain)

                Spacer()

                if model.service != nil {
                    Button("Disconnect", role: .destructive) {
                        model.disconnect()
                    }
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(look.palette.red)
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }

    private var appearanceCard: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Appearance")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(look.palette.mute)

            Picker("Appearance", selection: Binding(
                get: { model.preferences.followSystem ? "System" : (model.look.palette.dark ? "Dark" : "Light") },
                set: { value in
                    model.preferences.followSystem = value == "System"
                    if value != "System" { model.preferences.scheme = value == "Dark" ? .cleanDark : .cleanLight }
                }
            )) {
                ForEach(["System", "Light", "Dark"], id: \.self) { Text($0) }
            }
            .pickerStyle(.segmented)

            if model.appIcon.isAvailable {
                Text("App icon")
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(look.palette.mute)

                Picker("App icon", selection: Binding(
                    get: { model.appIcon.choice },
                    set: { choice in Task { await model.chooseAppIcon(choice) } }
                )) {
                    ForEach(AppIconChoice.allCases, id: \.self) { Text($0.label(device: model.appIcon.device)) }
                }
                .pickerStyle(.segmented)
                .disabled(model.appIcon.isChanging)
            }
        }
        .padding(14)
        .panelCard(look, radius: 14)
    }
}

/// First-run and server-editing connection sheet storing optional bearer tokens in Apple Keychain.
internal struct ServerSetupSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel

    @State private var urlText: String
    @State private var initialURL: String
    @State private var tokenText = ""
    @State private var connecting = false
    @State private var connectTask: Task<Void, Never>?
    @State private var connectStartGeneration: UInt64?
    @State private var errorMessage: String?

    internal init(model: BoardModel) {
        self.model = model
        let url = model.isDemoMode ? "" : (model.serverURL ?? "http://127.0.0.1:7780")
        _urlText = State(initialValue: url)
        _initialURL = State(initialValue: url)
    }

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Connect to server")
                            .ui(22, .bold, look)
                            .foregroundStyle(look.palette.foreground)
                        Text("Enter a local or Tailscale HTTPS URL. Bearer tokens are stored in Apple Keychain.")
                            .ui(13, .regular, look)
                            .foregroundStyle(look.palette.mute)
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        Text("Server URL")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(look.palette.mute)
                        TextField("https://drover.example.ts.net", text: $urlText)
                            .textFieldStyle(.plain)
                            .mono(14)
                            #if os(iOS)
                                .keyboardType(.URL)
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                            #endif
                            .padding(12)
                            .panelCard(look, radius: 10)

                        Text("Bearer token (optional)")
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(look.palette.mute)
                            .padding(.top, 4)
                        SecureField("Leave blank for open local/Tailscale serve", text: $tokenText)
                            .textFieldStyle(.plain)
                            .mono(14)
                            .padding(12)
                            .panelCard(look, radius: 10)
                    }
                    .disabled(connecting)

                    if let errorMessage {
                        Text(errorMessage)
                            .ui(13, .medium, look)
                            .foregroundStyle(look.palette.red)
                    }

                    Button(action: connect) {
                        HStack {
                            if connecting { ProgressView().controlSize(.small) }
                            Text(connecting ? "Connecting…" : "Connect")
                                .ui(15, .semibold, look)
                        }
                        .foregroundStyle(look.palette.background)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 13)
                        .background(look.palette.lead, in: RoundedRectangle(cornerRadius: look.radius(12)))
                    }
                    .buttonStyle(.plain)
                    .disabled(connecting || urlText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                    Button {
                        cancelConnect()
                        Task {
                            await model.useDemoFixtures()
                            dismiss()
                        }
                    } label: {
                        Text("Preview with Offline Demo Data")
                            .ui(14, .semibold, look)
                            .foregroundStyle(look.palette.link)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 11)
                            .panelCard(look, radius: 12)
                    }
                    .buttonStyle(.plain)
                }
                .padding(20)
            }
            .background(Backdrop())
            .navigationTitle("Connection")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .modifier(SheetEdits(dirty: urlText != initialURL || !tokenText.isEmpty,
                                 pending: connecting, required: model.service == nil,
                                 cancelPending: cancelConnect, model: model))
            .onDisappear {
                if model.hasPendingConnect || (connecting && connectStartGeneration == model.generation) {
                    cancelConnect()
                }
            }
        }
    }

    private func cancelConnect() {
        model.cancelPendingConnect()
        connectTask?.cancel()
        connectTask = nil
        connectStartGeneration = nil
        connecting = false
    }

    private func connect() {
        connectTask?.cancel()
        connecting = true
        connectStartGeneration = model.generation
        errorMessage = nil
        let targetURL = urlText
        let targetToken = tokenText
        connectTask = Task {
            defer {
                if !Task.isCancelled {
                    connecting = false
                    connectStartGeneration = nil
                    connectTask = nil
                }
            }
            do {
                try await model.connect(url: targetURL, token: targetToken)
                guard !Task.isCancelled else { return }
                dismiss()
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                errorMessage = error.localizedDescription
            }
        }
    }
}
