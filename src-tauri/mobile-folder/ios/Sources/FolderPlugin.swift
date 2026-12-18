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
