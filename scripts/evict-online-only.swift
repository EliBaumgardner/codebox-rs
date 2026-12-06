// Makes Dropbox (macOS File Provider) files online-only so they take no local disk space.
//
// Usage: xcrun swift evict-online-only.swift [--wait SECONDS] FILE...
//
// A file is made online-only only once Dropbox reports it uploaded; File Provider refuses
// to evict anything else. Files still uploading are re-checked every two seconds until
// --wait runs out, then skipped, so the next run catches them. Runtime failures (offline,
// not uploaded, eviction refused) are reported and never fail the caller: exit code is 0
// except for a usage error.

import Foundation

let pollInterval: TimeInterval = 2

var waitSeconds: TimeInterval = 0
var pending: [URL] = []
var arguments = CommandLine.arguments.dropFirst()
while let argument = arguments.popFirst() {
    if argument == "--wait" {
        guard let value = arguments.popFirst(), let seconds = TimeInterval(value) else {
            FileHandle.standardError.write("usage: evict-online-only.swift [--wait SECONDS] FILE...\n".data(using: .utf8)!)
            exit(2)
        }
        waitSeconds = seconds
    } else {
        pending.append(URL(fileURLWithPath: argument))
    }
}

enum Outcome {
    case evicted, alreadyOnlineOnly, notUploaded, notInDropbox, failed(String)
}

func attempt(_ url: URL) -> Outcome {
    var fresh = url
    fresh.removeAllCachedResourceValues()
    let keys: Set<URLResourceKey> = [.isUbiquitousItemKey, .ubiquitousItemIsUploadedKey, .ubiquitousItemDownloadingStatusKey]
    guard let values = try? fresh.resourceValues(forKeys: keys), values.isUbiquitousItem == true else {
        return .notInDropbox
    }
    if values.ubiquitousItemDownloadingStatus == .notDownloaded {
        return .alreadyOnlineOnly
    }
    if values.ubiquitousItemIsUploaded != true {
        return .notUploaded
    }
    do {
        try FileManager.default.evictUbiquitousItem(at: fresh)
        return .evicted
    } catch {
        return .failed(error.localizedDescription)
    }
}

var evicted = 0
var alreadyOnlineOnly = 0
var failed = 0
var skipped = 0
let deadline = Date().addingTimeInterval(waitSeconds)
while true {
    var stillUploading: [URL] = []
    for url in pending {
        switch attempt(url) {
        case .evicted:
            evicted += 1
        case .alreadyOnlineOnly:
            alreadyOnlineOnly += 1
        case .notUploaded:
            stillUploading.append(url)
        case .notInDropbox:
            skipped += 1
            print("skipped (not a Dropbox file): \(url.path)")
        case .failed(let reason):
            failed += 1
            print("failed: \(url.path): \(reason)")
        }
    }
    pending = stillUploading
    if pending.isEmpty || Date() >= deadline {
        break
    }
    Thread.sleep(forTimeInterval: pollInterval)
}
for url in pending {
    print("skipped (not uploaded yet, next run retries): \(url.path)")
}
skipped += pending.count

print("online-only: \(evicted) made online-only, \(alreadyOnlineOnly) already online-only, \(skipped) skipped, \(failed) failed")
