import PDFKit
import UIKit

/// Visor de PDF, con compartir y guardar.
final class PdfController: UIViewController {
    private let file: URL
    private let pdf = PDFView()
    private let name = UILabel()

    init(_ file: URL) {
        self.file = file
        super.init(nibName: nil, bundle: nil)
        modalPresentationStyle = .fullScreen
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("no se usa desde un diseño") }

    override var preferredStatusBarStyle: UIStatusBarStyle { .darkContent }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .white
        let back = Style.icon("chevron.left", "Volver")
        back.addAction(UIAction { [weak self] _ in self?.dismiss(animated: true) }, for: .touchUpInside)
        name.font = Style.serif(15)
        name.textColor = Style.navy
        name.lineBreakMode = .byTruncatingMiddle
        name.text = file.lastPathComponent
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let bar = UIStackView(arrangedSubviews: [back, name])
        bar.spacing = 12
        bar.alignment = .center
        bar.isLayoutMarginsRelativeArrangement = true
        bar.directionalLayoutMargins = .init(top: 8, leading: 12, bottom: 8, trailing: 12)

        let send = Style.action("Compartir", isMain: true)
        send.addAction(UIAction { [weak self, weak send] _ in
            guard let self, let send else { return }
            share(file, from: send)
        }, for: .touchUpInside)
        let save = Style.action("Guardar", isMain: false)
        save.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            present(UIDocumentPickerViewController(forExporting: [file], asCopy: true), animated: true)
        }, for: .touchUpInside)
        let actions = UIStackView(arrangedSubviews: [send, save])
        actions.spacing = 8
        actions.distribution = .fillEqually
        actions.isLayoutMarginsRelativeArrangement = true
        actions.directionalLayoutMargins = .init(top: 8, leading: 12, bottom: 8, trailing: 12)

        pdf.document = PDFDocument(url: file)
        pdf.autoScales = true
        pdf.backgroundColor = UIColor(white: 0.88, alpha: 1)
        let screen = UIStackView(arrangedSubviews: [bar, Style.rule(), pdf, actions])
        screen.axis = .vertical
        screen.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(screen)
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            screen.topAnchor.constraint(equalTo: safe.topAnchor),
            screen.bottomAnchor.constraint(equalTo: safe.bottomAnchor),
            screen.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
            screen.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
        ])
        NotificationCenter.default.addObserver(self, selector: #selector(count), name: .PDFViewPageChanged, object: pdf)
        count()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if pdf.document == nil { notify("Este PDF está dañado. Prueba a compartirlo con otra aplicación.") }
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        // Al girar se vuelve a ajustar al ancho.
        coordinator.animate(alongsideTransition: nil) { [pdf] _ in pdf.autoScales = true }
    }

    @objc private func count() {
        guard let document = pdf.document, let page = pdf.currentPage else { return }
        name.text = "\(document.index(for: page) + 1)/\(document.pageCount)  \(file.lastPathComponent)"
    }
}
