#if canImport(LeptosKitHealth)
import LeptosKitHealth
#endif
import SwiftUI
import WatchKit

#if canImport(LeptosKitHealth)
/// Lets this host build with SDK 0.5.1, whose health plugin can't be woken
/// yet. The plugin's own `registerLaunchHandlers()` wins over this one as soon
/// as it has it; then this can go.
@MainActor
private protocol HealthLaunchHandlers {}

extension HealthLaunchHandlers {
    static func registerLaunchHandlers() {}
}

extension HealthPlugin: HealthLaunchHandlers {}
#endif

@main
struct QuantWatchApp: App {
    @WKApplicationDelegateAdaptor(QuantWatchDelegate.self) var delegate

    var body: some Scene {
        WindowGroup {
            QuantWatchRootView()
        }
    }
}

final class QuantWatchDelegate: NSObject, WKApplicationDelegate {
    func applicationDidFinishLaunching() {
        excludeAppDataFromBackup()
        #if canImport(LeptosKitHealth)
        // HealthKit can start the app to tell it about new data, and looks for
        // the queries that are set up by the time launch finishes.
        HealthPlugin.registerLaunchHandlers()
        #endif
        // Note: WatchSyncPlugin activates WCSession.default after attaching
        // its delegate so incoming messages and transfers are never dropped.
    }

    private func excludeAppDataFromBackup() {
        do {
            var support = try FileManager.default.url(
                for: .applicationSupportDirectory,
                in: .userDomainMask,
                appropriateFor: nil,
                create: true
            )
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try support.setResourceValues(values)
        } catch {
            // Best-effort backup exclusion.
        }
    }
}

struct QuantWatchRootView: View {
    @StateObject private var guest = WatchGuest()

    var body: some View {
        GeometryReader { geometry in
            Group {
                switch guest.phase {
                case .loading:
                    ProgressView("Opening whelmo")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                case let .ready(controls):
                    QuantWatchScreen(controls: controls, press: guest.press)
                case let .failed(diagnostic):
                    ScrollView {
                        ContentUnavailableView(
                            "whelmo unavailable",
                            systemImage: "exclamationmark.circle",
                            description: Text(verbatim: diagnostic)
                        )
                    }
                }
            }
            .onChange(of: geometry.size, initial: true) { _, size in
                guest.layout(size)
            }
        }
        .preferredColorScheme(.dark)
    }
}
