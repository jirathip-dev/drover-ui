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
                Text("DEVICE ALERTS")
                    .mono(11, .bold)
                    .foregroundStyle(look.palette.mute)
                Spacer()
                TagBadge(
                    text: notif.permission.label,
                    tone: notif.permission.isGranted ? .good : (notif.permission == .denied ? .bad : .warn)
                )
            }

            Toggle(isOn: Binding(
                get: { model.preferences.alerts.enabled },
                set: { enabled in
                    if enabled {
                        Task {
                            let granted = await notif.enableAlerts()
                            model.preferences.alerts.enabled = granted
                        }
                    } else {
                        model.preferences.alerts.enabled = false
                    }
                }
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

    private var limitsAndSetupCard: some View {
        VStack(spacing: 0) {
            Button {
                dismiss()
                model.showLimits = true
            } label: {
                HStack(spacing: 10) {
                    Image(systemName: "gauge.with.dots.needle.67percent")
                        .foregroundStyle(look.palette.cyan)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(look.pack.barnTitle)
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
            look.palette.cyan
        case .ready:
            look.palette.green
        case .gaps(_, let required):
            required > 0 ? look.palette.red : look.palette.amber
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
                Text("SERVER & CACHE")
                    .mono(11, .bold)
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
            Text("APPEARANCE")
                .mono(11, .bold)
                .foregroundStyle(look.palette.mute)

            VStack(alignment: .leading, spacing: 6) {
                Text("Surface Style")
                    .ui(12, .semibold, look)
                    .foregroundStyle(look.palette.mute)
                Picker("Surface", selection: Binding(
                    get: { model.preferences.mode },
                    set: { model.preferences.mode = $0 }
                )) {
                    ForEach(LookMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("Theme Pack")
                    .ui(12, .semibold, look)
                    .foregroundStyle(look.palette.mute)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(PackID.allCases) { pack in
                            let active = model.preferences.pack == pack
                            Button(pack.label) { model.preferences.pack = pack }
                                .font(.system(size: 12, weight: active ? .bold : .medium, design: .monospaced))
                                .foregroundStyle(active ? look.palette.background : look.palette.foreground)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(
                                    active ? look.palette.lead : look.palette.background,
                                    in: RoundedRectangle(cornerRadius: look.radius(8))
                                )
                                .buttonStyle(.plain)
                        }
                    }
                }
            }

            Divider().overlay(look.palette.line)

            DisclosureGroup(isExpanded: $schemesExpanded) {
                VStack(spacing: 6) {
                    ForEach(SchemeID.allCases) { scheme in
                        let active = model.preferences.scheme == scheme
                        let p = scheme.palette
                        Button {
                            model.preferences.scheme = scheme
                        } label: {
                            HStack(spacing: 10) {
                                HStack(spacing: 2) {
                                    Circle().fill(p.background).frame(width: 12, height: 12)
                                        .overlay(Circle().strokeBorder(p.edge, lineWidth: 1))
                                    Circle().fill(p.green).frame(width: 10, height: 10)
                                    Circle().fill(p.amber).frame(width: 10, height: 10)
                                    Circle().fill(p.link).frame(width: 10, height: 10)
                                }
                                Text(scheme.label)
                                    .ui(13, active ? .bold : .regular, look)
                                    .foregroundStyle(look.palette.foreground)
                                Spacer()
                                if active {
                                    Image(systemName: "checkmark")
                                        .font(.system(size: 12, weight: .bold))
                                        .foregroundStyle(look.palette.green)
                                }
                            }
                            .padding(.vertical, 6)
                            .padding(.horizontal, 8)
                            .background(
                                active ? look.palette.lead.opacity(0.14) : Color.clear,
                                in: RoundedRectangle(cornerRadius: look.radius(8))
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.top, 6)
            } label: {
                HStack {
                    Text("Colour Scheme")
                        .ui(14, .semibold, look)
                        .foregroundStyle(look.palette.foreground)
                    Spacer()
                    Text(model.preferences.scheme.label)
                        .mono(12)
                        .foregroundStyle(look.palette.mute)
                }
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
    @State private var tokenText = ""
    @State private var connecting = false
    @State private var connectTask: Task<Void, Never>?
    @State private var connectStartGeneration: UInt64?
    @State private var errorMessage: String?

    internal init(model: BoardModel) {
        self.model = model
        _urlText = State(initialValue: model.isDemoMode ? "" : (model.serverURL ?? "http://127.0.0.1:7780"))
    }

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Connect to Drover")
                            .ui(22, .bold, look)
                            .foregroundStyle(look.palette.foreground)
                        Text("Enter your Drover server URL (LAN or HTTPS Tailscale). Bearer tokens are stored in Apple Keychain.")
                            .ui(13, .regular, look)
                            .foregroundStyle(look.palette.mute)
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        Text("SERVER URL")
                            .mono(11, .bold)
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

                        Text("BEARER TOKEN (OPTIONAL)")
                            .mono(11, .bold)
                            .foregroundStyle(look.palette.mute)
                            .padding(.top, 4)
                        SecureField("Leave blank for open local/Tailscale serve", text: $tokenText)
                            .textFieldStyle(.plain)
                            .mono(14)
                            .padding(12)
                            .panelCard(look, radius: 10)
                    }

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
            .navigationTitle("Drover Server")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                if model.service != nil {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") {
                            cancelConnect()
                            dismiss()
                        }
                    }
                }
            }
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
