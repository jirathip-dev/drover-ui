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

@main struct Bridge {
    static func main() throws {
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
