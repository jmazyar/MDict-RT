import Foundation
import SwiftRs
import Tauri
import UIKit
import UniformTypeIdentifiers
import WebKit

private struct FolderArgs: Decodable {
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
    private var pending: (invoke: Invoke, destination: URL)?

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

    @objc public func pickFolder(_ invoke: Invoke) throws {
        let args = try invoke.parseArgs(FolderArgs.self)
        DispatchQueue.main.async {
            guard self.pending == nil, let presenter = self.manager.viewController else {
                invoke.reject("Could not open the dictionary folder picker")
                return
            }
            self.pending = (invoke, URL(fileURLWithPath: args.destination, isDirectory: true))
            let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.folder], asCopy: false)
            picker.delegate = self
            presenter.present(picker, animated: true)
        }
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        pending?.invoke.resolve(["selected": false])
        pending = nil
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let request = pending else { return }
        pending = nil
        guard let folder = urls.first else {
            request.invoke.resolve(["selected": false])
            return
        }
        DispatchQueue.global(qos: .userInitiated).async {
            let scoped = folder.startAccessingSecurityScopedResource()
            defer { if scoped { folder.stopAccessingSecurityScopedResource() } }
            do {
                try self.importDictionaries(from: folder, to: request.destination)
                request.invoke.resolve(["selected": true])
            } catch {
                request.invoke.reject(error.localizedDescription)
            }
        }
    }

    private struct FileCopy {
        let source: URL
        let target: URL
        let size: Int64
    }

    // As deep as the app looks for .mdx files in a folder (MAX_SCAN_DEPTH in library.rs).
    private let maxScanDepth = 6
    // Room left on the device after copying, for settings and the web view.
    private let spaceMargin: Int64 = 32 * 1024 * 1024

    // Copies only what the app reads: each folder that holds an .mdx file, with everything in
    // it, since its resources may be in subfolders. Other files are left out, so choosing a
    // large folder does not copy all of it. The folders are listed first, so a folder without
    // dictionaries, or a full device, is reported before anything is copied.
    private func importDictionaries(from folder: URL, to destination: URL) throws {
        var files: [FileCopy] = []
        try collect(folder, to: destination, depth: 0, copyAll: false, into: &files)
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
            try manager.createDirectory(at: file.target.deletingLastPathComponent(), withIntermediateDirectories: true)
            // A coordinated read first downloads a file that is only in iCloud.
            var coordinationError: NSError?
            var copyError: Error?
            NSFileCoordinator().coordinate(readingItemAt: file.source, options: [], error: &coordinationError) { source in
                do {
                    try manager.copyItem(at: source, to: file.target)
                } catch {
                    copyError = error
                }
            }
            if let error = copyError ?? coordinationError { throw error }
        }
    }

    // `copyAll` is set inside a folder that holds a dictionary. Elsewhere only folders are
    // searched, as deep as the app looks for dictionaries.
    private func collect(_ source: URL, to destination: URL, depth: Int, copyAll: Bool, into files: inout [FileCopy]) throws {
        guard depth <= 64 else { throw CocoaError(.fileReadInvalidFileName) }
        let keys: Set<URLResourceKey> = [.isDirectoryKey, .isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey]
        var children: [(url: URL, name: String, isFolder: Bool, size: Int64)] = []
        for child in try FileManager.default.contentsOfDirectory(at: source, includingPropertiesForKeys: Array(keys)) {
            let attributes = try child.resourceValues(forKeys: keys)
            if attributes.isSymbolicLink == true { continue }
            if attributes.isDirectory == true {
                children.append((url: child, name: child.lastPathComponent, isFolder: true, size: 0))
            } else if attributes.isRegularFile == true {
                // A file that is only in iCloud is listed as ".name.icloud".
                var name = child.lastPathComponent
                if name.hasPrefix("."), name.hasSuffix(".icloud"), name.count > 8 {
                    name = String(name.dropFirst().dropLast(7))
                }
                let url = source.appendingPathComponent(name)
                let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? attributes.fileSize
                children.append((url: url, name: name, isFolder: false, size: Int64(size ?? 0)))
            }
        }
        let holdsDictionary = copyAll || children.contains { !$0.isFolder && $0.name.lowercased().hasSuffix(".mdx") }
        for child in children {
            let target = destination.appendingPathComponent(child.name)
            if child.isFolder {
                if holdsDictionary || depth < maxScanDepth {
                    try collect(child.url, to: target, depth: depth + 1, copyAll: holdsDictionary, into: &files)
                }
            } else if holdsDictionary {
                files.append(FileCopy(source: child.url, target: target, size: child.size))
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
