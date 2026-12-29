import Foundation
import SwiftRs
import Tauri
import UIKit
import UniformTypeIdentifiers
import WebKit

private struct LinkArgs: Decodable {
    let link: String
}

private struct KeepArgs: Decodable {
    let keep: String?
}

private struct CopyArgs: Decodable {
    let link: String
    let destination: String
}

private struct SelectionArgs: Decodable {
    let text: String
}

// When one word is selected, the text selection menu starts with "Look up", followed by
// the usual items such as Copy, Select All, and Share. Longer selections keep the system menu.
private enum SelectionMenu {
    // The newest selection in the page, as the page reports it.
    static var selection = ""
    static weak var webview: WKWebView?
    private static var installed = false

    static func install(on webview: WKWebView) {
        self.webview = webview
        guard #available(iOS 16.0, *), !installed, let viewClass = object_getClass(webview) else { return }
        installed = true
        // The web view builds its menu with buildMenu(with:). Extend its class's version,
        // as a subclass overriding it would.
        let selector = #selector(UIResponder.buildMenu(with:))
        typealias Build = @convention(c) (AnyObject, Selector, UIMenuBuilder) -> Void
        let previous = class_getInstanceMethod(viewClass, selector).map(method_getImplementation)
        let build: @convention(block) (AnyObject, UIMenuBuilder) -> Void = { view, builder in
            if let previous { unsafeBitCast(previous, to: Build.self)(view, selector, builder) }
            addLookUp(to: builder)
        }
        let implementation = imp_implementationWithBlock(build)
        if !class_addMethod(viewClass, selector, implementation, "v@:@"),
           let method = class_getInstanceMethod(viewClass, selector) {
            method_setImplementation(method, implementation)
        }
    }

    @available(iOS 16.0, *)
    private static func addLookUp(to builder: UIMenuBuilder) {
        let word = selection.trimmingCharacters(in: .whitespacesAndNewlines)
        guard builder.system == .context, !word.isEmpty,
              word.rangeOfCharacter(from: .whitespacesAndNewlines) == nil else { return }
        let lookUp = UIAction(title: "Look up") { _ in
            guard let data = try? JSONEncoder().encode(word), let quoted = String(data: data, encoding: .utf8) else { return }
            // The page looks up what is selected now; the reported word is the fallback.
            webview?.evaluateJavaScript(
                "(window.mdictLookupSelection?.() || window.mdictExternalLookup?.(\(quoted))) === true",
                completionHandler: nil)
        }
        builder.insertChild(UIMenu(title: "", options: .displayInline, children: [lookUp]), atStartOfMenu: .root)
    }
}

class FolderPlugin: Plugin, UIDocumentPickerDelegate, UIGestureRecognizerDelegate {
    private var pending: Invoke?
    // The folder chosen last, for a copy when the app cannot keep access to it.
    private var picked: URL?
    // The folders the app reads now. The one in use stays open to the app until another
    // folder has opened (releaseFolders).
    private var accessed: [URL] = []
    // Guards `picked` and `accessed`, which are used from background queues.
    private let state = DispatchQueue(label: "mdict-folder.state")

    // iOS has no system-wide Back, so a swipe from the left edge runs the page's own Back steps.
    @objc public override func load(webview: WKWebView) {
        let swipe = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(edgeSwiped(_:)))
        swipe.edges = .left
        swipe.delegate = self
        webview.addGestureRecognizer(swipe)
        SelectionMenu.install(on: webview)
    }

    @objc public func setSelection(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(SelectionArgs.self)
        DispatchQueue.main.async { SelectionMenu.selection = args.text }
        invoke.resolve()
    }

    @objc private func edgeSwiped(_ swipe: UIScreenEdgePanGestureRecognizer) {
        guard swipe.state == .ended, let webview = swipe.view as? WKWebView else { return }
        let distance = swipe.translation(in: webview)
        guard distance.x > 60, distance.x > abs(distance.y) else { return }
        webview.evaluateJavaScript("window.mdictBack?.() === true", completionHandler: nil)
    }

    // Let an edge swipe win over scrolling. Touches away from the edge scroll as usual.
    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldBeRequiredToFailBy otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        otherGestureRecognizer is UIPanGestureRecognizer
    }

    // The dictionaries are read where they are. A bookmark keeps the app's access to the
    // folder, so it can be read again at the next start.
    @objc public func pickFolder(_ invoke: Invoke) throws {
        DispatchQueue.main.async {
            guard self.pending == nil, var presenter = self.manager.viewController else {
                invoke.reject("Could not open the dictionary folder picker")
                return
            }
            // Shown over whatever is on screen, such as a share sheet: a controller that already
            // shows something cannot show the picker, and the choice would never come back.
            while let shown = presenter.presentedViewController, !shown.isBeingDismissed {
                presenter = shown
            }
            self.pending = invoke
            let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder], asCopy: false)
            picker.delegate = self
            presenter.present(picker, animated: true)
        }
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        pending?.resolve(["selected": false])
        pending = nil
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let invoke = pending else { return }
        pending = nil
        guard let folder = urls.first else {
            invoke.resolve(["selected": false])
            return
        }
        state.sync { picked = folder }
        DispatchQueue.global(qos: .userInitiated).async {
            let scoped = folder.startAccessingSecurityScopedResource()
            defer { if scoped { folder.stopAccessingSecurityScopedResource() } }
            do {
                var files: [Listed] = []
                try self.collect(folder, path: "", depth: 0, copyAll: false, into: &files)
                guard !files.isEmpty else {
                    throw ImportError("No .mdx files were found in the selected folder or its subfolders.")
                }
                var result: JsonObject = [
                    "selected": true,
                    "name": folder.lastPathComponent,
                    "size": Int(files.reduce(Int64(0)) { $0 + $1.size }),
                ]
                if let bookmark = try? folder.bookmarkData() {
                    result["link"] = bookmark.base64EncodedString()
                    result["persistent"] = true
                }
                invoke.resolve(result)
            } catch {
                invoke.reject(error.localizedDescription)
            }
        }
    }

    // Opens the folder behind a bookmark to the app, and downloads its dictionary files that
    // are only in iCloud, so the app can read them where they are.
    @objc public func listFolder(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(LinkArgs.self)
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                guard let data = Data(base64Encoded: args.link) else { throw ImportError("The folder link is invalid.") }
                var stale = false
                let folder = try URL(resolvingBookmarkData: data, bookmarkDataIsStale: &stale)
                self.state.sync {
                    if !self.accessed.contains(where: { $0.path == folder.path }),
                       folder.startAccessingSecurityScopedResource() {
                        self.accessed.append(folder)
                    }
                }
                var files: [Listed] = []
                try self.collect(folder, path: "", depth: 0, copyAll: false, into: &files)
                // A file that cannot be downloaded now, such as when offline, is left out, so
                // the dictionaries on the phone still open.
                for file in files where file.inCloud {
                    try? self.download(file.source)
                }
                var result: JsonObject = ["path": folder.path, "name": folder.lastPathComponent]
                if stale, let bookmark = try? folder.bookmarkData() {
                    result["link"] = bookmark.base64EncodedString()
                }
                invoke.resolve(result)
            } catch {
                invoke.reject(error.localizedDescription)
            }
        }
    }

    // Once a library opened: stops reading the other folders.
    @objc public func releaseFolders(_ invoke: Invoke) throws {
        let keep = try invoke.parseArgs(KeepArgs.self).keep
        state.sync {
            accessed.removeAll { folder in
                guard folder.path != keep else { return false }
                folder.stopAccessingSecurityScopedResource()
                return true
            }
        }
        invoke.resolve()
    }

    // For a folder the app cannot keep access to, when the user agreed to a copy.
    @objc public func copyFolder(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(CopyArgs.self)
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                var folder = self.state.sync { self.picked }
                if let data = Data(base64Encoded: args.link), !args.link.isEmpty {
                    var stale = false
                    folder = try URL(resolvingBookmarkData: data, bookmarkDataIsStale: &stale)
                }
                guard let folder else { throw ImportError("Choose the dictionary folder again.") }
                let scoped = folder.startAccessingSecurityScopedResource()
                defer { if scoped { folder.stopAccessingSecurityScopedResource() } }
                try self.importDictionaries(from: folder, to: URL(fileURLWithPath: args.destination, isDirectory: true))
                invoke.resolve(["selected": true])
            } catch {
                invoke.reject(error.localizedDescription)
            }
        }
    }

    private struct Listed {
        let source: URL
        let path: String
        let size: Int64
        let inCloud: Bool
    }

    // A coordinated read first downloads a file that is only in iCloud.
    private func download(_ file: URL, then read: ((URL) throws -> Void)? = nil) throws {
        var coordinationError: NSError?
        var readError: Error?
        NSFileCoordinator().coordinate(readingItemAt: file, options: [], error: &coordinationError) { source in
            do {
                try read?(source)
            } catch {
                readError = error
            }
        }
        if let error = readError ?? coordinationError { throw error }
    }

    // As deep as the app looks for .mdx files in a folder (MAX_SCAN_DEPTH in library.rs).
    private let maxScanDepth = 6
    // Room left on the device after copying, for settings and the web view.
    private let spaceMargin: Int64 = 32 * 1024 * 1024

    // The folders are listed first, so a full device is reported before anything is copied.
    private func importDictionaries(from folder: URL, to destination: URL) throws {
        var files: [Listed] = []
        try collect(folder, path: "", depth: 0, copyAll: false, into: &files)
        guard !files.isEmpty else {
            throw ImportError("No .mdx files were found in the selected folder or its subfolders.")
        }
        let needed = files.reduce(Int64(0)) { $0 + $1.size }
        if let free = try? destination.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
            .volumeAvailableCapacityForImportantUsage, needed + spaceMargin > free {
            throw ImportError("Not enough free space: the dictionaries need \(megabytes(needed)) MB and \(megabytes(free)) MB is free.")
        }
        let manager = FileManager.default
        for file in files {
            let target = destination.appendingPathComponent(file.path)
            try manager.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
            try download(file.source) { source in try manager.copyItem(at: source, to: target) }
        }
    }

    // Only what the app reads: each folder that holds an .mdx file, with everything in it,
    // since its resources may be in subfolders. Other files are left out, so choosing a large
    // folder does not list all of it. `copyAll` is set inside a folder that holds a dictionary;
    // elsewhere only folders are searched, as deep as the app looks for dictionaries.
    private func collect(_ source: URL, path: String, depth: Int, copyAll: Bool, into files: inout [Listed]) throws {
        guard depth <= 64 else { throw CocoaError(.fileReadInvalidFileName) }
        let keys: Set<URLResourceKey> = [.isDirectoryKey, .isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey]
        var children: [(url: URL, name: String, isFolder: Bool, size: Int64, inCloud: Bool)] = []
        for child in try FileManager.default.contentsOfDirectory(at: source, includingPropertiesForKeys: Array(keys)) {
            let attributes = try child.resourceValues(forKeys: keys)
            if attributes.isSymbolicLink == true { continue }
            if attributes.isDirectory == true {
                children.append((url: child, name: child.lastPathComponent, isFolder: true, size: 0, inCloud: false))
            } else if attributes.isRegularFile == true {
                // A file that is only in iCloud is listed as ".name.icloud".
                var name = child.lastPathComponent
                var inCloud = false
                if name.hasPrefix("."), name.hasSuffix(".icloud"), name.count > 8 {
                    name = String(name.dropFirst().dropLast(7))
                    inCloud = true
                }
                // A crafted name such as "....icloud" would leave "." or "..", outside the folder.
                if name.isEmpty || name == "." || name == ".." || name.contains("/") { continue }
                let url = source.appendingPathComponent(name)
                // A placeholder's own size is not the file's; only then is the size asked again.
                let size = inCloud
                    ? ((try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? attributes.fileSize)
                    : attributes.fileSize
                children.append((url: url, name: name, isFolder: false, size: Int64(size ?? 0), inCloud: inCloud))
            }
        }
        let holdsDictionary = copyAll || children.contains { !$0.isFolder && $0.name.lowercased().hasSuffix(".mdx") }
        for child in children {
            let childPath = path.isEmpty ? child.name : "\(path)/\(child.name)"
            if child.isFolder {
                if holdsDictionary || depth < maxScanDepth {
                    try collect(child.url, path: childPath, depth: depth + 1, copyAll: holdsDictionary, into: &files)
                }
            } else if holdsDictionary {
                files.append(Listed(source: child.url, path: childPath, size: child.size, inCloud: child.inCloud))
            }
        }
    }

    private func megabytes(_ bytes: Int64) -> Int64 {
        (bytes + 999_999) / 1_000_000
    }
}

private struct ImportError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

@_cdecl("init_plugin_mdict_folder")
public func initFolderPlugin() -> Plugin {
    FolderPlugin()
}
