import UIKit
import UniformTypeIdentifiers

// "MDict-RT" in the Share menu: opens the app with the shared text's first line,
// as mdictrt://lookup?word=…, and closes.
class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .clear
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        Task { @MainActor in
            if let word = await sharedWord(), let url = lookupURL(for: word) {
                open(url)
            }
            extensionContext?.completeRequest(returningItems: nil)
        }
    }

    private func sharedWord() async -> String? {
        let items = extensionContext?.inputItems as? [NSExtensionItem] ?? []
        var text = items.lazy.compactMap { $0.attributedContentText?.string }.first { !$0.isEmpty }
        for provider in items.flatMap({ $0.attachments ?? [] }) where text == nil {
            if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
                text = await plainText(from: provider)
            }
        }
        let line = text?.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        let word = String(line.trimmingCharacters(in: .whitespaces).prefix(200))
        return word.isEmpty ? nil : word
    }

    // Apps share text either as a string or as the text's bytes.
    private func plainText(from provider: NSItemProvider) async -> String? {
        let item = try? await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier, options: nil)
        switch item {
        case let text as String: return text
        case let data as Data: return String(data: data, encoding: .utf8)
        default: return nil
        }
    }

    private func lookupURL(for word: String) -> URL? {
        var components = URLComponents()
        components.scheme = "mdictrt"
        components.host = "lookup"
        components.queryItems = [URLQueryItem(name: "word", value: word)]
        // The app reads the query as form data, where "+" means a space: "C++" must stay "C++".
        components.percentEncodedQuery = components.percentEncodedQuery?
            .replacingOccurrences(of: "+", with: "%2B")
        return components.url
    }

    // Share extensions cannot open their app directly. The application object is reached
    // through the responder chain, and its open method is called through the Objective-C
    // runtime, since extensions may only use extension-safe APIs.
    private func open(_ url: URL) {
        var responder: UIResponder? = self
        while let current = responder {
            if current is UIApplication {
                let selector = NSSelectorFromString("openURL:options:completionHandler:")
                guard let method = class_getInstanceMethod(object_getClass(current), selector) else { return }
                typealias Open = @convention(c) (AnyObject, Selector, NSURL, NSDictionary, AnyObject?) -> Void
                unsafeBitCast(method_getImplementation(method), to: Open.self)(current, selector, url as NSURL, NSDictionary(), nil)
                return
            }
            responder = current.next
        }
    }
}
