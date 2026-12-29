import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    private let main = MainController()
    private var background = UIBackgroundTaskIdentifier.invalid

    func application(_ app: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        window = UIWindow(frame: UIScreen.main.bounds)
        window?.overrideUserInterfaceStyle = .light
        window?.tintColor = Style.green
        window?.rootViewController = main
        window?.makeKeyAndVisible()
        DispatchQueue.global(qos: .utility).async { Documents.clean() }
        return true
    }

    /// Un documento que se compartió desde Word u otra aplicación.
    func application(_ app: UIApplication, open url: URL, options: [UIApplication.OpenURLOptionsKey: Any]) -> Bool {
        guard url.isFileURL else { return false }
        main.receive(url)
        return true
    }

    /// iOS solo da unos segundos en segundo plano: alcanzan para copiar algo de otra aplicación y volver.
    func applicationDidEnterBackground(_ app: UIApplication) {
        background = app.beginBackgroundTask { [weak self] in self?.endBackground() }
    }

    func applicationWillEnterForeground(_ app: UIApplication) {
        endBackground()
        main.resume()
    }

    private func endBackground() {
        guard background != .invalid else { return }
        UIApplication.shared.endBackgroundTask(background)
        background = .invalid
    }
}
