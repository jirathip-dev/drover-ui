// Backlog drawer (enqueue unqueued fleet issues + Spike option) and New Issue creator sheet.
import DroverFFI
import SwiftUI

internal struct BacklogSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel

    @State private var creating = false
    private var busy: Bool { model.busyIDs.contains { $0.hasPrefix("enq:") } }
    @State private var filterRepo: String?

    init(model: BoardModel) {
        self.model = model
        _filterRepo = State(initialValue: model.selectedRepo)
    }
    @State private var query = ""
    @State private var spikeMode = false

    private var filtered: [FfiFleetIssue] {
        model.backlogIssues.filter { issue in
            if let filterRepo, issue.repo != filterRepo { return false }
            guard !query.isEmpty else { return true }
            let q = query.lowercased()
            return issue.title.lowercased().contains(q)
                || issue.repo.lowercased().contains(q)
                || "#\(issue.number)".contains(q)
                || issue.labels.contains(where: { $0.lowercased().contains(q) })
        }
    }

    internal var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 8) {
                        TextField("Search backlog…", text: $query)
                            .textFieldStyle(.plain)
                            .ui(14, .regular, look)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .panelCard(look, radius: 10)

                        Toggle("Spike · 30 min", isOn: $spikeMode)
                            .toggleStyle(.button)
                            .fixedSize(horizontal: false, vertical: true)
                            .tint(look.palette.link)
                            .font(.footnote.weight(.semibold))
                    }

                    if !model.repos.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                repoChip(name: nil, label: "All")
                                ForEach(model.repos) { repo in
                                    repoChip(name: repo.name, label: repo.name)
                                }
                            }
                        }
                    }

                    if filtered.isEmpty {
                        EmptyStateCard(
                            icon: "tray",
                            title: "Backlog empty",
                            subtitle: "All matching open issues are already queued."
                        )
                    } else {
                        ForEach(filtered) { issue in
                            VStack(alignment: .leading, spacing: 8) {
                                HStack(spacing: 6) {
                                    Label("\(issue.repo)#\(issue.number)", systemImage: FfiIcon.inbox.symbol)
                                        .font(.footnote.weight(.medium))
                                        .foregroundStyle(look.palette.link)
                                    if issue.paused {
                                        TagBadge(text: "paused", tone: .neutral)
                                    }
                                    Spacer()
                                    Button(spikeMode ? "Queue Spike" : "Enqueue", systemImage: "plus") {
                                        Task {
                                            await model.enqueueIssue(
                                                repo: issue.repo,
                                                issue: issue.number,
                                                spike: spikeMode,
                                                timeboxSecs: spikeMode ? 1_800 : nil
                                            )
                                        }
                                    }
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(look.palette.background)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .background(
                                        spikeMode ? look.palette.link : look.palette.green,
                                        in: RoundedRectangle(cornerRadius: look.radius(8))
                                    )
                                    .buttonStyle(.plain)
                                }
                                Text(issue.title)
                                    .ui(14, .medium, look)
                                    .foregroundStyle(look.palette.foreground)
                                if !issue.labels.isEmpty {
                                    FieldLine(spacing: 4) {
                                        ForEach(issue.labels.prefix(4), id: \.self) { label in
                                            TagBadge(text: label, tone: .neutral)
                                        }
                                    }
                                }
                            }
                            .padding(.vertical, Metrics.row)
                            .overlay(alignment: .bottom) { RowRule() }
                        }
                    }
                }
                .padding(16)
            }
            .background(Backdrop())
            .interactiveDismissDisabled(busy)
            .boardSheet(isPresented: $creating, model: model) { NewIssueSheet(model: model) }
            .navigationTitle("Backlog (\(filtered.count))")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("New issue") { creating = true }.disabled(busy)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }.disabled(busy)
                }
            }
        }
    }

    private func repoChip(name: String?, label: String) -> some View {
        let selected = filterRepo == name
        return Button(label) { filterRepo = name }
            .font(.system(size: 12, weight: selected ? .bold : .medium, design: .monospaced))
            .foregroundStyle(selected ? look.palette.background : look.palette.foreground)
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(
                selected ? look.palette.lead : look.palette.card,
                in: RoundedRectangle(cornerRadius: look.radius(10))
            )
            .buttonStyle(.plain)
    }
}

internal struct NewIssueSheet: View {
    @Environment(\.look) private var look
    @Environment(\.dismiss) private var dismiss
    let model: BoardModel

    @State private var repo: String
    @State private var initialRepo: String
    @State private var title = ""
    @State private var bodyText = ""
    @State private var labelsText = ""
    @State private var enqueue = true
    @State private var submitting = false

    internal init(model: BoardModel) {
        self.model = model
        let validSelected = model.selectedRepo.flatMap { selected in
            model.repos.isEmpty || model.repos.contains(where: { $0.name == selected }) ? selected : nil
        }
        let original = validSelected ?? model.repos.first?.name ?? ""
        _repo = State(initialValue: original)
        _initialRepo = State(initialValue: original)
    }

    internal var body: some View {
        NavigationStack {
            Form {
                Section("Repository") {
                    if model.repos.isEmpty {
                        TextField("Repository name", text: $repo)
                    } else {
                        Picker("Repo", selection: $repo) {
                            ForEach(model.repos) { r in
                                Text(r.name).tag(r.name)
                            }
                        }
                    }
                }

                Section("Issue") {
                    TextField("Title", text: $title)
                    TextField("Labels (comma-separated)", text: $labelsText)
                    TextEditor(text: $bodyText)
                        .frame(minHeight: 120)
                }

                Section {
                    Toggle("Enqueue immediately", isOn: $enqueue)
                }
            }
            .scrollContentBackground(.hidden)
            .background(Backdrop())
            .disabled(submitting)
            .modifier(SheetEdits(dirty: !title.isEmpty || !bodyText.isEmpty || !labelsText.isEmpty || repo != initialRepo || !enqueue,
                                 pending: submitting, model: model))
            .navigationTitle("New issue")
            #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Create") { submit() }
                        .disabled(
                            submitting
                                || repo.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                || title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        )
                }
            }
        }
    }

    private func submit() {
        let trimmedRepo = repo.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedTitle = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !submitting, !trimmedRepo.isEmpty, !trimmedTitle.isEmpty else { return }
        submitting = true
        let labels = labelsText
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        Task {
            defer { submitting = false }
            let ok = await model.createIssue(
                repo: trimmedRepo, title: trimmedTitle, body: bodyText, labels: labels, enqueue: enqueue
            )
            if ok { dismiss() }
        }
    }
}
