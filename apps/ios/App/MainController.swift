import UIKit
import UniformTypeIdentifiers
import WebKit

/// El SGD dentro de la aplicación, con TramiteDoc integrado.
final class MainController: UIViewController {
    /// Lo que se espera a que conteste el SGD, en segundos.
    private static let patience: TimeInterval = 30
    /// Lo que dura una conexión que llegó a funcionar, en segundos.
    private static let stable: TimeInterval = 10
    /// El SGD abre TramiteDoc solo en navegadores que conoce.
    private static let agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) "
        + "Chrome/140.0.0.0 Safari/537.36"

    private let dot = UIView()
    private let status = UILabel()
    private let texts = UIStackView()
    private let progress = UIProgressView(progressViewStyle: .bar)
    private let web = UIView()
    private let menu = Style.icon("ellipsis", "Más opciones")
    /// Página principal y, encima, las ventanas que abre el SGD.
    private var pages: [WKWebView] = []
    private var watching: NSKeyValueObservation?

    /// Enlace con el que el SGD abrió TramiteDoc, para poder reconectarlo.
    private var link: String?
    private var started = Date.distantPast
    private var isConnected = false
    private var isLost = false
    private var wanted: URL?
    private var question: UIAlertController?
    private var downloads: [ObjectIdentifier: URL] = [:]

    override var preferredStatusBarStyle: UIStatusBarStyle { .darkContent }

    override func viewDidLoad() {
        super.viewDidLoad()
        Core.listener = self
        view.backgroundColor = .white
        dot.layer.cornerRadius = 5
        let title = UILabel()
        let brand = NSMutableAttributedString(string: "SGD ", attributes: [.foregroundColor: Style.brand])
        brand.append(NSAttributedString(string: "Móvil", attributes: [.foregroundColor: Style.green]))
        title.attributedText = brand
        title.font = Style.serif(20)
        title.setContentHuggingPriority(.required, for: .horizontal)
        title.setContentCompressionResistancePriority(.required, for: .horizontal)
        status.font = .systemFont(ofSize: 13)
        status.textColor = Style.muted
        status.accessibilityIdentifier = "estado"
        status.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        texts.addArrangedSubview(title)
        texts.addArrangedSubview(status)
        let folder = Style.icon("folder.fill", "Documentos")
        folder.addAction(UIAction { [weak self] _ in self?.coreOpenFolder() }, for: .touchUpInside)
        menu.showsMenuAsPrimaryAction = true
        menu.menu = UIMenu(children: [
            UIAction(title: "Recargar") { [weak self] _ in self?.pages.last?.reload() },
            UIAction(title: "Reconectar TramiteDoc") { [weak self] _ in self?.reconnect() },
            UIAction(title: "Ir al inicio") { [weak self] _ in self?.goHome() },
            UIAction(title: "Cambiar de SGD") { [weak self] _ in self?.chooseSite() },
        ])
        let bar = UIStackView(arrangedSubviews: [dot, texts, folder, menu])
        bar.spacing = 8
        bar.setCustomSpacing(12, after: dot)
        bar.alignment = .center
        bar.isLayoutMarginsRelativeArrangement = true
        bar.directionalLayoutMargins = .init(top: 6, leading: 16, bottom: 6, trailing: 12)
        progress.progressTintColor = Style.green
        progress.trackTintColor = .clear
        let screen = UIStackView(arrangedSubviews: [bar, Style.rule(), progress, web])
        screen.axis = .vertical
        screen.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(screen)
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            dot.widthAnchor.constraint(equalToConstant: 10),
            dot.heightAnchor.constraint(equalToConstant: 10),
            screen.topAnchor.constraint(equalTo: safe.topAnchor),
            screen.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            screen.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
            // Con el teclado abierto, la página se acorta para que se vea el campo.
            screen.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])
        arrange(isWide: view.bounds.width > view.bounds.height)
        say("")
        goHome()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if home == nil, presentedViewController == nil { chooseSite() }
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        arrange(isWide: size.width > size.height)
    }

    /// De pie, el estado va debajo del nombre; en horizontal, al lado, para dejar alto a la página.
    private func arrange(isWide: Bool) {
        texts.axis = isWide ? .horizontal : .vertical
        texts.spacing = isWide ? 12 : 0
    }

    /// Estado de TramiteDoc: el texto y el color del punto.
    private func say(_ text: String, _ color: UIColor = Style.line) {
        let site = home.map(name) ?? "Elige a qué SGD ingresas"
        status.text = text.isEmpty ? site : "\(site) · \(text)"
        dot.backgroundColor = color
    }

    // MARK: Páginas

    /// Página de ingreso elegida, o nulo la primera vez. La versión de pruebas puede abrir el SGD simulado.
    private var home: URL? {
        #if DEBUG
            if let test = ProcessInfo.processInfo.environment["SGD_PRUEBA"] { return URL(string: test) }
        #endif
        let site = UserDefaults.standard.string(forKey: "sitio")
        return Core.sites.first { $0.absoluteString == site }
    }

    /// Nombre corto de un SGD, el primero de su dirección: `sgdgeresa`.
    private func name(_ site: URL) -> String {
        String(site.host?.split(separator: ".").first ?? "")
    }

    private func chooseSite() {
        let sheet = UIAlertController(title: "¿A qué SGD ingresas?", message: nil, preferredStyle: .alert)
        for site in Core.sites {
            let action = UIAlertAction(title: name(site), style: .default) { [weak self] _ in
                guard let self, site != home else { return }
                // La sesión de TramiteDoc es del sistema anterior.
                Core.stop()
                UserDefaults.standard.set(site.absoluteString, forKey: "sitio")
                goHome()
            }
            sheet.addAction(action)
            if site == home { sheet.preferredAction = action }
        }
        if home != nil { sheet.addAction(UIAlertAction(title: "Cancelar", style: .cancel)) }
        topmost.present(sheet, animated: true)
    }

    private func goHome() {
        link = nil
        isLost = false
        while let page = pages.last { close(page) }
        guard let home else { return say("") }
        say("Abriendo…")
        // Una página nueva: «atrás» no debe volver a otro SGD.
        let settings = WKWebViewConfiguration()
        settings.defaultWebpagePreferences.preferredContentMode = .desktop
        settings.preferences.javaScriptCanOpenWindowsAutomatically = true
        open(WKWebView(frame: .zero, configuration: settings))
            .load(URLRequest(url: home, timeoutInterval: Self.patience))
    }

    @discardableResult
    private func open(_ page: WKWebView) -> WKWebView {
        page.customUserAgent = Self.agent
        page.navigationDelegate = self
        page.uiDelegate = self
        page.allowsBackForwardNavigationGestures = true
        page.translatesAutoresizingMaskIntoConstraints = false
        web.addSubview(page)
        NSLayoutConstraint.activate([
            page.topAnchor.constraint(equalTo: web.topAnchor),
            page.bottomAnchor.constraint(equalTo: web.bottomAnchor),
            page.leadingAnchor.constraint(equalTo: web.leadingAnchor),
            page.trailingAnchor.constraint(equalTo: web.trailingAnchor),
        ])
        pages.append(page)
        watch()
        return page
    }

    private func close(_ page: WKWebView) {
        page.stopLoading()
        page.removeFromSuperview()
        pages.removeAll { $0 === page }
        watch()
    }

    private func watch() {
        progress.isHidden = false
        watching = pages.last?.observe(\.estimatedProgress, options: .initial) { [weak self] page, _ in
            MainActor.assumeIsolated {
                self?.progress.progress = Float(page.estimatedProgress)
                self?.progress.alpha = page.estimatedProgress < 1 ? 1 : 0
            }
        }
    }

    private func showProblem(_ page: WKWebView) {
        let site = home.map(name) ?? ""
        say("Sin respuesta", Style.failed)
        page.loadHTMLString("""
        <meta name=viewport content='width=device-width'>
        <body style='font:16px -apple-system;color:#1B1F2A;padding:16px'>
        <div style='border:1px solid #C9D0DB;border-radius:14px;padding:20px'>
        <h3 style='font-family:ui-serif;color:#1F2A44;margin-top:0'>No se pudo abrir \(site)</h3>
        <p>Revisa el Internet. Si otras páginas funcionan, ese sistema puede estar fuera de servicio.</p>
        <p>Para reintentar: menú ⋯ → Ir al inicio. Para usar otro: menú ⋯ → Cambiar de SGD.</p></div>
        """, baseURL: nil)
    }

    // MARK: TramiteDoc

    private func connect(_ link: String) {
        isLost = false
        started = Date()
        if let error = Core.start(link: link, device: UIDevice.current.model) {
            notify(error)
        } else {
            isConnected = true
        }
    }

    private func reconnect() {
        if let link { connect(link) } else { notify("Primero ingresa al SGD: TramiteDoc se conecta solo.") }
    }

    /// Al volver a la aplicación: iOS corta las conexiones de las que quedan en segundo plano.
    func resume() {
        if isLost, let link { connect(link) }
    }

    /// Un documento de otra aplicación: se guarda con el nombre que espera el SGD.
    func receive(_ source: URL) {
        let kind = Documents.isPdf(source) ? "pdf" : "docx"
        var targets: [URL] = []
        for draft in Documents.drafts() {
            let target = draft.deletingPathExtension().appendingPathExtension(kind)
            if !targets.contains(target) { targets.append(target) }
        }
        guard !targets.isEmpty else {
            return notify("Primero genera el documento en el SGD; luego comparte aquí su PDF.")
        }
        let sheet = UIAlertController(title: "¿De qué documento es?", message: nil, preferredStyle: .alert)
        for target in targets.prefix(8) {
            sheet.addAction(UIAlertAction(title: target.lastPathComponent, style: .default) { [weak self] _ in
                self?.save(source, as: target)
            })
        }
        sheet.addAction(UIAlertAction(title: "Cancelar", style: .cancel))
        topmost.present(sheet, animated: true)
    }

    private func save(_ source: URL, as target: URL) {
        DispatchQueue.global(qos: .userInitiated).async {
            let error = Documents.receive(source, as: target)
            DispatchQueue.main.async { [weak self] in
                self?.notify(error ?? "Listo. Ahora cárgalo en el SGD: \(target.lastPathComponent)")
            }
        }
    }

    private func pickPdf(for target: URL) {
        wanted = target
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.pdf])
        picker.directoryURL = target.deletingLastPathComponent()
        picker.delegate = self
        topmost.present(picker, animated: true)
    }

    private func show(_ file: URL) {
        if Documents.isPdf(file) {
            topmost.present(PdfController(file), animated: true)
            return
        }
        let text = "Está en Archivos › En mi iPhone › SGD Móvil › \(file.deletingLastPathComponent().lastPathComponent). "
            + "Ábrelo desde Word, guárdalo, y expórtalo a PDF en esa misma carpeta, con el mismo nombre."
        let alert = UIAlertController(title: file.lastPathComponent, message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Abrir con…", style: .default) { [weak self] _ in
            guard let self else { return }
            share(file, from: menu)
        })
        alert.addAction(UIAlertAction(title: "Cerrar", style: .cancel))
        topmost.present(alert, animated: true)
    }

    private func actions(_ file: URL) {
        let sheet = UIAlertController(title: file.lastPathComponent, message: nil, preferredStyle: .alert)
        sheet.addAction(UIAlertAction(title: "Abrir", style: .default) { [weak self] _ in self?.show(file) })
        sheet.addAction(UIAlertAction(title: "Compartir", style: .default) { [weak self] _ in
            guard let self else { return }
            share(file, from: menu)
        })
        sheet.addAction(UIAlertAction(title: "Elegir su PDF", style: .default) { [weak self] _ in
            self?.pickPdf(for: file.deletingPathExtension().appendingPathExtension("pdf"))
        })
        sheet.addAction(UIAlertAction(title: "Borrar del celular", style: .destructive) { [weak self] _ in
            self?.confirmDelete(file)
        })
        sheet.addAction(UIAlertAction(title: "Cancelar", style: .cancel))
        topmost.present(sheet, animated: true)
    }

    private func confirmDelete(_ file: URL) {
        let text = "Lo que ya cargaste al SGD no se borra."
        let alert = UIAlertController(title: "¿Borrar \(file.lastPathComponent) de este celular?", message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Borrar", style: .destructive) { _ in
            try? FileManager.default.removeItem(at: file)
        })
        alert.addAction(UIAlertAction(title: "Cancelar", style: .cancel))
        topmost.present(alert, animated: true)
    }
}

extension MainController: CoreListener {
    func coreOpen(_ file: URL) {
        say("Conectado con el SGD.", Style.on)
        show(file)
    }

    func coreOpenFolder() {
        let files = Documents.drafts()
        if files.isEmpty { return notify("Aquí aparecerán los documentos que generes en el SGD.") }
        let list = ListController(files) { [weak self] file in self?.actions(file) }
        topmost.present(UINavigationController(rootViewController: list), animated: true)
    }

    func coreMissing(_ file: URL) {
        // El SGD puede preguntar dos veces: al verificar y al cargar.
        guard Documents.isPdf(file), question?.presentingViewController == nil else { return }
        let text = "Para cargar \(file.lastPathComponent):\n\n1. En Word, exporta el documento a PDF.\n"
            + "2. Compártelo con SGD Móvil, o elígelo aquí.\n3. Vuelve a cargarlo en el SGD."
        let alert = UIAlertController(title: "Falta el PDF", message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Elegir PDF", style: .default) { [weak self] _ in self?.pickPdf(for: file) })
        alert.addAction(UIAlertAction(title: "Cerrar", style: .cancel))
        question = alert
        topmost.present(alert, animated: true)
    }

    func coreStatus(_ text: String) {
        say(text, Style.on)
    }

    func coreFinished(_ session: UInt64, error: String?) {
        isConnected = false
        // Sin enlace, solo fue la comprobación de requisitos.
        say(error ?? (link == nil ? "" : "TramiteDoc desconectado"), error == nil ? Style.line : Style.failed)
        isLost = error != nil && link != nil
        // Si no duró nada, insistir enseguida no ayuda: se reintenta al volver a la aplicación.
        let isActive = UIApplication.shared.applicationState == .active
        if isLost, isActive, Date().timeIntervalSince(started) > Self.stable, let link { connect(link) }
    }
}

extension MainController: UIDocumentPickerDelegate {
    func documentPicker(_ picker: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let source = urls.first, let target = wanted else { return }
        // Si ya es el documento esperado, no hay nada que copiar.
        if source.standardizedFileURL == target.standardizedFileURL { return notify("Listo. Ahora vuelve a cargarlo en el SGD.") }
        save(source, as: target)
    }
}

extension MainController: WKNavigationDelegate {
    func webView(_ page: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url, let scheme = url.scheme?.lowercased() else { return decisionHandler(.cancel) }
        if scheme == "tramitedoc" {
            decisionHandler(.cancel)
            // La comprobación de requisitos es de un solo uso: no sirve para reconectar.
            if url.absoluteString.contains("accion=TraDoc") { link = url.absoluteString }
            return connect(url.absoluteString)
        }
        let isWeb = scheme == "https" || scheme == "http"
        let isInside = url.host?.lowercased() == home?.host?.lowercased()
        if scheme == "about" || scheme == "blob" || isWeb && (isInside || action.targetFrame?.isMainFrame == false) {
            return decisionHandler(action.shouldPerformDownload ? .download : .allow)
        }
        decisionHandler(.cancel)
        // Otras páginas, correos y teléfonos no se abren dentro de la sesión del SGD.
        if isWeb || scheme == "mailto" || scheme == "tel" { UIApplication.shared.open(url) }
    }

    func webView(_ page: WKWebView, decidePolicyFor response: WKNavigationResponse,
                 decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        let disposition = (response.response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Disposition") ?? ""
        let isAttachment = disposition.lowercased().hasPrefix("attachment")
        decisionHandler(isAttachment || !response.canShowMIMEType ? .download : .allow)
    }

    func webView(_: WKWebView, navigationAction _: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_: WKWebView, navigationResponse _: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_: WKWebView, didCommit _: WKNavigation!) {
        if !isConnected, !isLost { say("") }
    }

    func webView(_ page: WKWebView, didFailProvisionalNavigation _: WKNavigation!, withError error: Error) {
        let error = error as NSError
        // Cancelar una carga, o convertirla en descarga, no es un fallo.
        let isStopped = error.code == NSURLErrorCancelled || error.domain == "WebKitErrorDomain"
        if !isStopped { showProblem(page) }
    }

    func webViewWebContentProcessDidTerminate(_ page: WKWebView) {
        page.reload()
    }
}

extension MainController: WKDownloadDelegate {
    func download(_ download: WKDownload, decideDestinationUsing _: URLResponse, suggestedFilename: String,
                  completionHandler: @escaping (URL?) -> Void) {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appendingPathComponent((suggestedFilename as NSString).lastPathComponent)
        downloads[ObjectIdentifier(download)] = file
        completionHandler(file)
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let file = downloads.removeValue(forKey: ObjectIdentifier(download)) else { return }
        if Documents.isPdf(file) { show(file) } else { share(file, from: menu) }
    }

    func download(_ download: WKDownload, didFailWithError _: Error, resumeData _: Data?) {
        downloads[ObjectIdentifier(download)] = nil
        notify("No se pudo descargar. Inténtalo de nuevo.")
    }
}

extension MainController: WKUIDelegate {
    func webView(_: WKWebView, createWebViewWith settings: WKWebViewConfiguration, for _: WKNavigationAction,
                 windowFeatures _: WKWindowFeatures) -> WKWebView? {
        let page = open(WKWebView(frame: .zero, configuration: settings))
        let back = Style.icon("xmark", "Cerrar ventana")
        back.backgroundColor = .white
        back.translatesAutoresizingMaskIntoConstraints = false
        back.addAction(UIAction { [weak self, weak page] _ in page.map { self?.close($0) } }, for: .touchUpInside)
        page.addSubview(back)
        NSLayoutConstraint.activate([
            back.topAnchor.constraint(equalTo: page.topAnchor, constant: 8),
            back.trailingAnchor.constraint(equalTo: page.trailingAnchor, constant: -8),
        ])
        return page
    }

    func webViewDidClose(_ page: WKWebView) {
        if pages.count > 1 { close(page) }
    }

    func webView(_: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame _: WKFrameInfo,
                 completionHandler: @escaping () -> Void) {
        ask(message, buttons: [("Aceptar", .default, completionHandler)])
    }

    func webView(_: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame _: WKFrameInfo,
                 completionHandler: @escaping (Bool) -> Void) {
        ask(message, buttons: [
            ("Cancelar", .cancel, { completionHandler(false) }),
            ("Aceptar", .default, { completionHandler(true) }),
        ])
    }

    func webView(_: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?,
                 initiatedByFrame _: WKFrameInfo, completionHandler: @escaping (String?) -> Void) {
        let alert = UIAlertController(title: nil, message: prompt, preferredStyle: .alert)
        alert.addTextField { $0.text = defaultText }
        alert.addAction(UIAlertAction(title: "Cancelar", style: .cancel) { _ in completionHandler(nil) })
        alert.addAction(UIAlertAction(title: "Aceptar", style: .default) { [weak alert] _ in
            completionHandler(alert?.textFields?.first?.text)
        })
        topmost.present(alert, animated: true)
    }

    private func ask(_ message: String, buttons: [(String, UIAlertAction.Style, () -> Void)]) {
        let alert = UIAlertController(title: nil, message: message, preferredStyle: .alert)
        for (name, style, action) in buttons {
            alert.addAction(UIAlertAction(title: name, style: style) { _ in action() })
        }
        topmost.present(alert, animated: true)
    }
}
