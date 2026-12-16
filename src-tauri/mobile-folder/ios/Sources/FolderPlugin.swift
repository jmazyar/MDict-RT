import Foundation
import SwiftRs
import Tauri
import UIKit
import UniformTypeIdentifiers
import WebKit

private struct FolderArgs: Decodable {
    let destination: String
}

class FolderPlugin: Plugin, UIDocumentPickerDelegate, UIGestureRecognizerDelegate {
    private var pending: (invoke: Invoke, destination: URL)?

    // iOS has no system-wide Back, so a swipe from the left edge runs the page's own Back steps.
    @objc public override func load(webview: WKWebView) {
        let swipe = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(edgeSwiped(_:)))
        swipe.edges = .left
        swipe.delegate = self
        webview.addGestureRecognizer(swipe)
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
            var coordinationError: NSError?
            var copyError: Error?
            NSFileCoordinator().coordinate(readingItemAt: folder, options: [], error: &coordinationError) { source in
                do {
                    try self.copyDirectory(source, to: request.destination, depth: 0)
                } catch {
                    copyError = error
                }
            }
            if let error = copyError ?? coordinationError {
                request.invoke.reject(error.localizedDescription)
            } else {
                request.invoke.resolve(["selected": true])
            }
        }
    }

    private func copyDirectory(_ source: URL, to destination: URL, depth: Int) throws {
        guard depth <= 64 else { throw CocoaError(.fileReadInvalidFileName) }
        let files = FileManager.default
        let keys: Set<URLResourceKey> = [.isDirectoryKey, .isRegularFileKey, .isSymbolicLinkKey]
        for child in try files.contentsOfDirectory(at: source, includingPropertiesForKeys: Array(keys)) {
            let attributes = try child.resourceValues(forKeys: keys)
            if attributes.isSymbolicLink == true { continue }
            let target = destination.appendingPathComponent(child.lastPathComponent)
            if attributes.isDirectory == true {
                try files.createDirectory(at: target, withIntermediateDirectories: false)
                try copyDirectory(child, to: target, depth: depth + 1)
            } else if attributes.isRegularFile == true {
                try files.copyItem(at: child, to: target)
            }
        }
    }
}

@_cdecl("init_plugin_mdict_folder")
public func initFolderPlugin() -> Plugin {
    FolderPlugin()
}
