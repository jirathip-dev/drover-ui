import Foundation

enum Refused: Error {
    case unknownShape(String)
    case bytesLeftOver(Int)
}

func pass<Value>(
    _ sent: Data,
    _ read: (inout (data: Data, offset: Data.Index)) throws -> Value,
    _ write: (Value, inout [UInt8]) -> Void
) throws -> [UInt8] {
    var reader = (data: sent, offset: sent.startIndex)
    let value = try read(&reader)
    guard reader.offset == sent.endIndex else { throw Refused.bytesLeftOver(sent.endIndex - reader.offset) }
    var back: [UInt8] = []
    write(value, &back)
    return back
}

func framed(_ bytes: some Collection<UInt8>) -> Data {
    withUnsafeBytes(of: UInt32(bytes.count).bigEndian) { Data($0) } + Data(bytes)
}

func check(_ holds: Bool, _ what: String) {
    guard !holds else { return }
    FileHandle.standardError.write(Data("\(what)\n".utf8))
    exit(1)
}

func calls(in folder: URL) async throws {
    check(eventsScreenful() > 0, "a call without arguments")
    check(quotaTone(leftPct: 0) == .bad, "a call with one argument")
    check(petPose(act: .idle, moving: false, ms: 0) == petPose(act: .idle, moving: false, ms: 0, mark: nil), "a default")
    check(parseDeepLink(url: "drover://asks/q1") == .ask(id: "q1"), "a case with a value")
    check(parseDeepLink(url: "https://example.org") == nil, "an empty answer")
    let ask = FfiAskRecord(
        id: "a", repo: "r", issue: nil, kind: "question", question: "?", options: [], status: "open", answer: nil,
        answeredBy: nil, createdAt: 0, answeredAt: nil, images: [])
    check(try askTextAnswer(ask: ask, draft: " yes ") == "yes", "a call that can fail")
    var approval = ask
    approval.kind = "design-approval"
    approval.options = ["Approve design", "Request revisions"]
    do {
        _ = try askTextAnswer(ask: approval, draft: " ")
        check(false, "an empty reply was accepted")
    } catch FfiError.Local {}
    try clearFleetSnapshot(path: folder.appending(path: "fleet.json").path)
    let client = try DroverFfiClient(config: FfiServerConfig(
        baseUrl: "http://127.0.0.1:9", bearerToken: nil, retryMs: 1000, timeoutSecs: 1, cachePath: nil))
    check(client.state().snapshot.queue.isEmpty, "a new client has an empty board")
    do {
        _ = try await client.health()
        check(false, "a closed port answered")
    } catch FfiError.Network {}
    do {
        try await client.markPrReady(repo: "r", number: 1)
        check(false, "a closed port answered")
    } catch FfiError.Network {}
}

@main struct Bridge {
    static func main() async throws {
        if let folder = CommandLine.arguments.dropFirst().first {
            return try await calls(in: URL(filePath: folder, directoryHint: .isDirectory))
        }
        var sent = FileHandle.standardInput.readDataToEndOfFile()
        var answer = Data()
        func next() -> Data {
            let count = sent.prefix(4).reduce(0) { $0 << 8 | Int($1) }
            let frame = Data(sent.dropFirst(4).prefix(count))
            sent = sent.dropFirst(4 + count)
            return frame
        }
        while !sent.isEmpty {
            let name = String(decoding: next(), as: UTF8.self)
            do {
                answer.append(framed(try cross(name, next())))
            } catch {
                FileHandle.standardError.write(Data("\(name): \(error)\n".utf8))
                exit(1)
            }
        }
        FileHandle.standardOutput.write(answer)
    }
}
