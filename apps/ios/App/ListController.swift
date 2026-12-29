import UIKit

/// Documentos de trabajo: el tipo, el nombre y cuándo cambió cada uno.
final class ListController: UITableViewController {
    private let files: [URL]
    private let choose: (URL) -> Void

    init(_ files: [URL], choose: @escaping (URL) -> Void) {
        self.files = files
        self.choose = choose
        super.init(style: .insetGrouped)
        title = "Mis documentos"
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("no se usa desde un diseño") }

    override func viewDidLoad() {
        super.viewDidLoad()
        navigationController?.navigationBar.titleTextAttributes = [.font: Style.serif(18), .foregroundColor: Style.navy]
        navigationItem.rightBarButtonItem = UIBarButtonItem(title: "Cerrar", primaryAction: UIAction { [weak self] _ in
            self?.dismiss(animated: true)
        })
        tableView.register(UITableViewCell.self, forCellReuseIdentifier: "documento")
    }

    override func tableView(_: UITableView, numberOfRowsInSection _: Int) -> Int { files.count }

    override func tableView(_: UITableView, titleForFooterInSection _: Int) -> String? {
        "También están en Archivos › En mi iPhone › SGD Móvil."
    }

    override func tableView(_ table: UITableView, cellForRowAt index: IndexPath) -> UITableViewCell {
        let cell = table.dequeueReusableCell(withIdentifier: "documento", for: index)
        let file = files[index.row]
        var content = cell.defaultContentConfiguration()
        content.text = file.lastPathComponent
        content.secondaryText = Documents.modified(file).formatted(.relative(presentation: .named))
        content.image = UIImage(systemName: Documents.isPdf(file) ? "doc.richtext.fill" : "doc.text.fill")
        content.imageProperties.tintColor = Documents.isPdf(file) ? Style.failed : Style.brand
        cell.contentConfiguration = content
        return cell
    }

    override func tableView(_: UITableView, didSelectRowAt index: IndexPath) {
        let file = files[index.row]
        dismiss(animated: true) { [choose] in choose(file) }
    }
}
