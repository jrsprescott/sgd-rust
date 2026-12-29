import Foundation

/// Lo que pide el núcleo durante una sesión. Llega en el hilo principal.
protocol CoreListener: AnyObject {
    func coreOpen(_ file: URL)
    func coreOpenFolder()
    func coreMissing(_ file: URL)
    func coreStatus(_ text: String)
    func coreFinished(_ session: UInt64, error: String?)
}

/// Núcleo en Rust (`apps/ios/nucleo`). Los errores vuelven como texto para el usuario, o nulo.
enum Core {
    static weak var listener: CoreListener?
    /// Sesión vigente. Las anteriores pueden avisar tarde de que terminaron.
    private(set) static var session: UInt64 = 0

    static let sites: [URL] = (take(sgd_sites()) ?? "").split(separator: "\n").compactMap { URL(string: String($0)) }

    static func start(link: String, device: String) -> String? {
        session += 1
        return take(sgd_start(session, link, Documents.root.path, Documents.hidden.path, device) { session, kind, text in
            let text = text.map { String(cString: $0) }
            DispatchQueue.main.async { Core.tell(session, kind, text) }
        })
    }

    static func stop() {
        sgd_stop()
    }

    static func receive(_ source: URL, as target: URL) -> String? {
        take(sgd_receive(Documents.root.path, Documents.hidden.path, source.path, target.path))
    }

    private static func tell(_ from: UInt64, _ kind: Int32, _ text: String?) {
        guard from == session, let listener else { return }
        switch Int(kind) {
        case Int(SGD_OPEN): listener.coreOpen(URL(fileURLWithPath: text ?? ""))
        case Int(SGD_OPEN_FOLDER): listener.coreOpenFolder()
        case Int(SGD_MISSING): listener.coreMissing(URL(fileURLWithPath: text ?? ""))
        case Int(SGD_STATUS): listener.coreStatus(text ?? "")
        default: listener.coreFinished(from, error: text)
        }
    }

    private static func take(_ text: UnsafeMutablePointer<CChar>?) -> String? {
        guard let text else { return nil }
        defer { sgd_free(text) }
        return String(cString: text)
    }
}
