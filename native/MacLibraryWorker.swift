#if os(macOS)
import AppKit
import Foundation

// iTunesLibrary materializes the entire library for a refresh or a missing cover.
// Run these occasional scans in a short-lived process so browsing never retains it.
@_cdecl("pw_library_worker") public func pwLibraryWorker(_ operation: Int32) -> Int32 {
    let owner = DispatchSource.makeProcessSource(identifier: getppid(), eventMask: .exit, queue: .global())
    owner.setEventHandler { Darwin.exit(0) }
    owner.resume()
    defer { owner.cancel() }
    do {
        let input = FileHandle.standardInput.readDataToEndOfFile()
        let data: Data
        if operation == 1 {
            data = try JSONEncoder().encode(Artwork.extract(JSONDecoder().decode([String].self, from: input)))
        } else {
            try Library.read().save()
            data = try JSONEncoder().encode(true)
        }
        try FileHandle.standardOutput.write(contentsOf: data)
        return 0
    } catch { return 1 }
}

actor MacLibraryWorker {
    static let shared = MacLibraryWorker()

    func run<I: Encodable, O: Decodable>(_ operation: String, input payload: I) throws -> O {
        guard let executable = Bundle.main.executableURL else { throw PlayerError("The music library helper could not be located.") }
        let process = Process(), input = Pipe(), output = Pipe()
        process.executableURL = executable
        process.arguments = ["--library-worker", operation]
        process.standardInput = input
        process.standardOutput = output
        try process.run()
        let timeout = DispatchWorkItem { if process.isRunning { process.terminate() } }
        DispatchQueue.global().asyncAfter(deadline: .now() + 90, execute: timeout)
        defer { timeout.cancel() }
        do {
            try input.fileHandleForWriting.write(contentsOf: JSONEncoder().encode(payload))
            try input.fileHandleForWriting.close()
            let data = try output.fileHandleForReading.readToEnd() ?? Data()
            process.waitUntilExit()
            guard process.terminationStatus == 0,
                  let replies = try? JSONDecoder().decode(O.self, from: data) else { throw PlayerError("The music library scan did not finish.") }
            return replies
        } catch {
            if process.isRunning { process.terminate() }
            throw error
        }
    }
}
#endif
