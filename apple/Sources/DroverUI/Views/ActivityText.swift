import DroverFFI
import SwiftUI

/// Render only typed tokens from the shared parser. Log text never becomes executable markup.
struct ActivityText: View {
    @Environment(\.look) private var look
    let blocks: [FfiActivityBlock]

    var body: some View {
        LazyVStack(alignment: .leading, spacing: Metrics.inline) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                ActivitySection(block: block)
                    .id([String(index), block.kind, block.label, block.lines.first?.text ?? "", block.status])
            }
        }.textSelection(.enabled)
    }
}

extension FfiActivityLine {
    var text: String { spans.map(\.text).joined() }

    func styled(_ colors: Palette, base: Color) -> AttributedString {
        var result = AttributedString()
        for span in spans {
            var part = AttributedString(span.text)
            part.foregroundColor = switch span.ink {
            case "keyword": colors.purple
            case "type": colors.cyan
            case "comment": colors.mute
            case "string": colors.green
            case "number": colors.amber
            case "macro", "link", "inline": colors.link
            default: base
            }
            if span.ink == "inline" { part.font = .system(.footnote, design: .monospaced) }
            if let raw = span.link, let url = URL(string: raw), url.host != nil,
               ["https", "http"].contains(url.scheme?.lowercased() ?? "") { part.link = url }
            result.append(part)
        }
        return result
    }
}

private struct ActivitySection: View {
    @Environment(\.look) private var look
    let block: FfiActivityBlock
    @State private var expanded = false
    private var colors: Palette { look.palette }
    private var content: String { block.lines.map(\.text).joined(separator: "\n") }
    private var longCommand: Bool { block.folds }
    private var failed: Bool { block.status == "failed" }

    @ViewBuilder var body: some View {
        switch block.kind {
        case "prompt":
            DisclosureGroup("Original request · \(block.lines.count) lines", isExpanded: $expanded) {
                prose
            }.multilineTextAlignment(.leading).foregroundStyle(colors.mute).font(.subheadline)
        case "code", "diff":
            VStack(spacing: 5) {
                HStack {
                    Text(block.label).foregroundStyle(colors.mute)
                    Spacer()
                    Button("Copy", systemImage: "doc.on.doc") { Clipboard.copy(content) }
                        .buttonStyle(.plain).foregroundStyle(colors.link)
                }.font(.caption).padding(.horizontal, 10)
                source
            }
            .padding(.vertical, 8)
            .background(colors.card, in: .rect(cornerRadius: 9))
        case "tool":
            VStack(alignment: .leading, spacing: 6) {
                if longCommand && !failed {
                    DisclosureGroup(isExpanded: $expanded) { source } label: { commandTitle }
                } else {
                    commandTitle
                    if longCommand { source }
                }
            }.padding(.vertical, 4)
        case "heading": prose.font(.headline).padding(.top, 5)
        case "error": Label { prose } icon: { Image(systemName: "exclamationmark.circle") }
                .foregroundStyle(colors.red)
        case "bullet": HStack(alignment: .firstTextBaseline) { Text("•"); prose }
        case "quote": prose.padding(.leading, 10).overlay(alignment: .leading) { Rectangle().fill(colors.edge).frame(width: 2) }
        default: prose.font(.subheadline)
        }
    }

    private var commandTitle: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Image(systemName: "terminal").foregroundStyle(colors.mute)
            Text(verbatim: block.command)
                .multilineTextAlignment(.leading)
                .lineLimit(longCommand && !failed ? 2 : nil)
                .font(.system(.footnote, design: .monospaced)).foregroundStyle(colors.foreground)
                .frame(maxWidth: .infinity, alignment: .leading)
            if !block.status.isEmpty {
                Text(block.status).font(.caption.weight(.semibold))
                    .foregroundStyle(failed ? colors.red : (block.status == "completed" ? colors.green : colors.mute))
            }
        }
    }

    private var prose: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(Array(block.lines.enumerated()), id: \.offset) { _, line in
                Text(line.styled(colors, base: block.kind == "error" ? colors.red : colors.foreground))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    private func base(_ line: FfiActivityLine) -> Color {
        switch line.kind {
        case "del": colors.red
        case "add": colors.green
        case "meta": colors.mute
        default: colors.foreground
        }
    }

    private var source: some View {
        ScrollView(.horizontal) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(block.lines.enumerated()), id: \.offset) { _, line in
                    let color = base(line)
                    Text(line.spans.isEmpty ? AttributedString(" ") : line.styled(colors, base: color))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 10).padding(.vertical, 1)
                        .background(["add", "del"].contains(line.kind) ? color.opacity(0.11) : .clear)
                }
            }
            .font(.system(.footnote, design: .monospaced))
            .fixedSize(horizontal: true, vertical: false)
        }
        .scrollIndicators(.visible)
    }
}
