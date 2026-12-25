import DroverFFI
import SwiftUI

/// Render only typed tokens from the shared parser. Log text never becomes executable markup.
struct ActivityText: View {
    @Environment(\.look) private var look
    let blocks: [FfiActivityBlock]

    init(blocks: [FfiActivityBlock]) { self.blocks = blocks }

    init(_ text: String, lane: Bool = false) {
        blocks = activityBlocks(raw: text, lane: lane)
    }

    var body: some View {
        LazyVStack(alignment: .leading, spacing: Metrics.inline) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                HStack(alignment: .firstTextBaseline, spacing: 7) {
                    if !block.marker.isEmpty {
                        Text(verbatim: block.marker).foregroundStyle(look.palette.mute)
                            .font(.subheadline).monospacedDigit()
                    }
                    ActivitySection(block: block)
                }
                .padding(.leading, block.quoted > 0 ? CGFloat(block.quoted) * 9 : 0)
                .overlay(alignment: .leading) {
                    if block.quoted > 0 { Rectangle().fill(look.palette.edge).frame(width: 2) }
                }
                .padding(.leading, CGFloat(block.indent) * 14)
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
            case "number": colors.foreground
            case "macro", "link", "inline": colors.link
            default: base
            }
            if span.ink == "inline" {
                part.font = .system(.footnote, design: .monospaced)
                part.backgroundColor = colors.card
            }
            var intent: InlinePresentationIntent = []
            if span.strong { intent.insert(.stronglyEmphasized) }
            if span.emphasis { intent.insert(.emphasized) }
            if span.strike { intent.insert(.strikethrough) }
            if !intent.isEmpty { part.inlinePresentationIntent = intent }
            if let raw = span.link, let url = URL(string: raw), url.host != nil,
               ["https", "http"].contains(url.scheme?.lowercased() ?? "") { part.link = url; part.foregroundColor = colors.link }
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
        case "heading":
            prose.font(block.label == "h1" ? .title3 : .headline).fontWeight(.semibold).padding(.top, 5)
        case "rule": Divider().padding(.vertical, 5)
        case "table": table
        case "error": Label { prose } icon: { Image(systemName: "exclamationmark.circle") }
                .foregroundStyle(colors.red)
        default: prose.font(.subheadline)
        }
    }

    private var table: some View {
        let count = max(1, block.columns.count)
        return ScrollView(.horizontal) {
            Grid(alignment: .topLeading, horizontalSpacing: 0, verticalSpacing: 0) {
                ForEach(0..<(block.lines.count / count), id: \.self) { row in
                    GridRow {
                        ForEach(Array(block.columns.enumerated()), id: \.offset) { col, align in
                            let cell = block.lines[row * count + col]
                            Text(cell.styled(colors, base: colors.foreground))
                                .font(.footnote.weight(cell.kind == "th" ? .semibold : .regular))
                                .frame(maxWidth: 240, alignment: .leading)
                                .padding(.horizontal, 10).padding(.vertical, 6)
                                .gridColumnAlignment(align == "right" ? .trailing : align == "center" ? .center : .leading)
                        }
                    }.background(row.isMultiple(of: 2) ? colors.card : Color.clear)
                }
            }
            .overlay { RoundedRectangle(cornerRadius: 5).stroke(colors.edge, lineWidth: 1) }
            .padding(1)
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

    private var source: some View { ActivitySource(block: block) }
}

/// Source lines keep their own width, so a long one scrolls sideways inside its card.
struct ActivitySource: View {
    @Environment(\.look) private var look
    let block: FfiActivityBlock
    private var colors: Palette { look.palette }

    private func base(_ line: FfiActivityLine) -> Color {
        switch line.kind {
        case "del": colors.red
        case "add": colors.green
        case "meta": colors.mute
        default: colors.foreground
        }
    }

    var body: some View {
        ScrollView(.horizontal) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(block.lines.enumerated()), id: \.offset) { _, line in
                    let color = base(line)
                    Text(line.spans.isEmpty ? AttributedString(" ") : line.styled(colors, base: color))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 10).padding(.vertical, 1)
                        .background { Rectangle().fill(["add", "del"].contains(line.kind) ? color.opacity(0.11) : .clear) }
                }
            }
            .font(.system(.footnote, design: .monospaced))
            .fixedSize(horizontal: true, vertical: false)
        }
        .scrollIndicators(.visible)
    }
}
