import UIKit

/// Colores y piezas comunes, los mismos que en Android.
enum Style {
    static let navy = UIColor(red: 0x1F / 255, green: 0x2A / 255, blue: 0x44 / 255, alpha: 1)
    static let brand = UIColor(red: 0x2B / 255, green: 0x5A / 255, blue: 0xA5 / 255, alpha: 1)
    static let green = UIColor(red: 0x0F / 255, green: 0x76 / 255, blue: 0x6E / 255, alpha: 1)
    static let line = UIColor(red: 0xC9 / 255, green: 0xD0 / 255, blue: 0xDB / 255, alpha: 1)
    static let muted = UIColor(red: 0x5A / 255, green: 0x64 / 255, blue: 0x78 / 255, alpha: 1)
    static let on = UIColor(red: 0x2F / 255, green: 0x7D / 255, blue: 0x32 / 255, alpha: 1)
    static let failed = UIColor(red: 0xB4 / 255, green: 0x23 / 255, blue: 0x2F / 255, alpha: 1)

    static func serif(_ size: CGFloat) -> UIFont {
        let font = UIFont.systemFont(ofSize: size, weight: .bold)
        return font.fontDescriptor.withDesign(.serif).map { UIFont(descriptor: $0, size: size) } ?? font
    }

    /// Botón cuadrado con borde.
    static func icon(_ symbol: String, _ name: String) -> UIButton {
        let button = UIButton(type: .system)
        button.setImage(UIImage(systemName: symbol), for: .normal)
        button.tintColor = navy
        button.accessibilityLabel = name
        button.layer.borderWidth = 1
        button.layer.borderColor = line.cgColor
        button.layer.cornerRadius = 10
        button.widthAnchor.constraint(equalToConstant: 40).isActive = true
        button.heightAnchor.constraint(equalToConstant: 40).isActive = true
        return button
    }

    /// Botón ancho: relleno si es el principal, con borde si no.
    static func action(_ name: String, isMain: Bool) -> UIButton {
        let button = UIButton(type: .system)
        button.setTitle(name, for: .normal)
        button.titleLabel?.font = .systemFont(ofSize: 15, weight: .bold)
        button.setTitleColor(isMain ? .white : green, for: .normal)
        button.backgroundColor = isMain ? green : .white
        button.layer.borderWidth = 1
        button.layer.borderColor = green.cgColor
        button.layer.cornerRadius = 12
        button.heightAnchor.constraint(equalToConstant: 46).isActive = true
        return button
    }

    static func rule() -> UIView {
        let rule = UIView()
        rule.backgroundColor = brand
        rule.heightAnchor.constraint(equalToConstant: 2).isActive = true
        return rule
    }
}

extension UIViewController {
    /// La pantalla que está encima de todas, que es la única que puede mostrar otra.
    var topmost: UIViewController {
        var top = self
        while let next = top.presentedViewController, !next.isBeingDismissed { top = next }
        return top
    }

    func notify(_ text: String) {
        let alert = UIAlertController(title: nil, message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "Entendido", style: .default))
        topmost.present(alert, animated: true)
    }

    /// Menú para enviar el archivo a otra aplicación o guardarlo en Archivos.
    func share(_ file: URL, from view: UIView) {
        let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = view
        sheet.popoverPresentationController?.sourceRect = view.bounds
        topmost.present(sheet, animated: true)
    }
}
