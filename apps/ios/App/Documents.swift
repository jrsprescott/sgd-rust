import Foundation

/// Documentos del SGD. Los de trabajo se ven en la aplicación Archivos: En mi iPhone › SGD Móvil.
enum Documents {
    static let root = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
    /// Lo que se baja solo para verlo.
    static let hidden = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("TDOCUMENTOS")

    static func isPdf(_ file: URL) -> Bool {
        file.pathExtension.lowercased() == "pdf"
    }

    /// Documentos de trabajo, del más reciente al más antiguo.
    static func drafts() -> [URL] {
        let files = FileManager.default
        let years = (try? files.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        return years
            .flatMap { (try? files.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil)) ?? [] }
            .filter { ["pdf", "docx", "doc"].contains($0.pathExtension.lowercased()) }
            .sorted { modified($0) > modified($1) }
    }

    static func modified(_ file: URL) -> Date {
        let values = try? FileManager.default.attributesOfItem(atPath: file.path)
        return values?[.modificationDate] as? Date ?? .distantPast
    }

    /// Borra lo que se bajó solo para verlo hace más de una semana.
    static func clean() {
        let temporary = hidden.appendingPathComponent("TEMP")
        let limit = Date().addingTimeInterval(-7 * 24 * 3600)
        for file in (try? FileManager.default.contentsOfDirectory(at: temporary, includingPropertiesForKeys: nil)) ?? []
        where modified(file) < limit {
            try? FileManager.default.removeItem(at: file)
        }
    }

    /// Copia lo que dio otra aplicación y lo guarda como `target`. Devuelve el error, o nulo.
    static func receive(_ source: URL, as target: URL) -> String? {
        let isScoped = source.startAccessingSecurityScopedResource()
        defer { if isScoped { source.stopAccessingSecurityScopedResource() } }
        let partial = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        do {
            try FileManager.default.copyItem(at: source, to: partial)
        } catch {
            return "No se pudo leer el documento. Guárdalo en el celular e inténtalo de nuevo."
        }
        return Core.receive(partial, as: target)
    }
}
