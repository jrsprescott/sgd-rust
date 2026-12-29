import XCTest

/// Recorre la aplicación contra el SGD simulado, y abre las páginas de ingreso reales. Deja capturas en `CAPTURAS`.
final class Recorrido: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = false
        app.launchArguments = ["-AppleLanguages", "(es)", "-AppleLocale", "es_PE"]
    }

    private func shot(_ name: String) {
        let folder = URL(fileURLWithPath: "/tmp/capturas")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: folder.appendingPathComponent("\(name).png"))
    }

    private func wait(_ element: XCUIElement, _ seconds: TimeInterval = 15, line: UInt = #line) {
        if !element.waitForExistence(timeout: seconds) {
            shot("fallo-\(line)")
            XCTFail("no apareció \(element)", line: line)
        }
    }

    private func status(_ text: String, line: UInt = #line) {
        wait(app.staticTexts.matching(NSPredicate(format: "identifier == 'estado' AND label CONTAINS %@", text)).firstMatch, line: line)
    }

    func testTramiteDoc() {
        app.launchEnvironment["SGD_PRUEBA"] = "http://localhost:8281/"
        app.launch()
        let link = app.webViews.links["1. Conectar TramiteDoc"]
        wait(link, 40)
        link.tap()
        status("Conectado")
        shot("1-conectado")

        app.webViews.buttons["2. Ver PDF"].tap()
        wait(app.buttons["Compartir"])
        shot("2-pdf")
        app.buttons["Compartir"].tap()
        sleep(3)
        shot("3-compartir")
        app.terminate()

        app.launch()
        wait(link, 40)
        link.tap()
        status("Conectado")
        app.webViews.buttons["3. Generar documento"].tap()
        wait(app.buttons["Abrir con…"])
        shot("4-word")
        app.buttons["Cerrar"].tap()
        app.webViews.buttons["5. Cargar PDF"].tap()
        wait(app.buttons["Elegir PDF"])
        shot("5-falta-pdf")
        app.buttons["Cerrar"].tap()
        app.buttons["Documentos"].tap()
        wait(app.staticTexts["OFICIO-R1752-2026.docx"])
        shot("6-documentos")
        app.buttons["Cerrar"].tap()

        // Al volver de otra aplicación sigue atendiendo.
        XCUIDevice.shared.press(.home)
        sleep(20)
        app.activate()
        status("Conectado")
        XCUIDevice.shared.orientation = .landscapeLeft
        sleep(2)
        shot("7-horizontal")
        app.webViews.buttons["2. Ver PDF"].tap()
        wait(app.buttons["Compartir"])
        shot("8-pdf-horizontal")
        XCUIDevice.shared.orientation = .portrait
    }

    /// Solo la página pública de ingreso; no escribe usuario ni contraseña.
    func testIngresoReal() {
        app.launch()
        wait(app.buttons["sgdgrll"])
        shot("9-elegir")
        app.buttons["sgdgrll"].tap()
        sleep(25)
        shot("10-ingreso")
    }
}
