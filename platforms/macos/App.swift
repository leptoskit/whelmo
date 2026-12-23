import AppKit
import LeptosKitBridge
#if canImport(LeptosKitHomeWidgets)
import LeptosKitHomeWidgets
#endif

// The resident core in quant_service: the daemon worker and the menu-bar item.
@_silgen_name("quant_desktop_start")
private func quantDesktopStart(_ cache: UnsafePointer<CChar>?) -> Int32
@_silgen_name("quant_desktop_stop")
private func quantDesktopStop()
/// The next guest to start draws the panel.
@_silgen_name("quant_desktop_next_is_panel")
private func quantDesktopNextIsPanel()
/// Whether the panel is down.
@_silgen_name("quant_desktop_panel")
private func quantDesktopPanel(_ open: Bool)
/// How to show the widget the core draws. The bytes are only good for the call.
@_silgen_name("quant_desktop_widget")
private func quantDesktopWidget(_ publish: @convention(c) (UnsafePointer<UInt8>, Int) -> Void)
/// A button in the widget was pressed, so many seconds ago.
@_silgen_name("quant_desktop_widget_press")
private func quantDesktopWidgetPress(_ button: UnsafePointer<CChar>, _ age: UInt32)

/// whelmo is a desktop app that also lives in the menu bar. The status item and
/// everything that talks to the daemon are native Rust, started here at launch.
/// The window and the panel that drops down from the item each show a leptoskit
/// guest, created the first time it opens. Opening whelmo opens the window, and
/// the Dock shows it for as long as the window is there. Opened at login, it
/// stays in the menu bar and loads neither.
@main
@MainActor
final class MacApp: NSObject, NSApplicationDelegate, NSWindowDelegate {
    fileprivate static let isPreview = Bundle.main.bundleIdentifier == "dev.leptoskit.quant.preview"
    fileprivate static let windowTitle = isPreview ? "whelmo Preview" : "whelmo"
    private var window: NSWindow?
    private var controller: LeptosKitMacViewController?
    private lazy var quick = QuickPanel { [weak self] in
        quantDesktopNextIsPanel()
        return self?.makeGuest()
    }
    /// The preview's own menu-bar item, for its panel to hang from. The app's
    /// is made by the core, which a preview never starts.
    private var previewItem: NSStatusItem?
    private var terminating = false
    /// `BACKGROUND` in crates/quant_service/src/autostart.rs, which the login
    /// entry passes.
    private static let opensQuietly = CommandLine.arguments.contains("--background")
    private static let windowSize = NSSize(width: 860, height: 780)
    /// `window` in crates/quant_app/src/palette.rs.
    fileprivate static let windowColor = NSColor(name: nil) { appearance in
        appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            ? NSColor(srgbRed: 0x12 / 255, green: 0x0B / 255, blue: 0x33 / 255, alpha: 1)
            : NSColor(srgbRed: 0xF7 / 255, green: 0xF4 / 255, blue: 0xFF / 255, alpha: 1)
    }
    private static let minimumWindowSize = NSSize(width: 420, height: 360)

    static func main() {
        let app = NSApplication.shared
        let delegate = MacApp()
        app.setActivationPolicy(isPreview ? .regular : .accessory)
        app.delegate = delegate
        app.run()
        withExtendedLifetime(delegate) {}
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if Self.isPreview {
            openQuant(nil)
            addPreviewItem()
            Snapshots.startIfAsked(self)
            return
        }
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let cache = caches.appendingPathComponent(Bundle.main.bundleIdentifier ?? "Quant")
        DesktopWidget.start()
        guard quantDesktopStart(cache.path) == 0 else {
            fail(CocoaError(.featureUnsupported), title: "whelmo couldn't start")
            return
        }
        if !Self.opensQuietly { openQuant(nil) }
        Snapshots.startIfAsked(self)
    }

    private func addPreviewItem() {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = NSImage(
            systemSymbolName: "waveform", accessibilityDescription: Self.windowTitle
        )
        item.button?.target = self
        item.button?.action = #selector(togglePanel(_:))
        previewItem = item
    }

    /// Drops the panel down from the menu-bar item, or puts it away. The core
    /// sends this when the item is clicked.
    @objc func togglePanel(_ sender: Any?) { quick.toggle() }

    /// Puts the panel away.
    @objc func closePanel(_ sender: Any?) { quick.close() }

    /// The mouse let go of the item, which clears its highlight. The item stays
    /// lit while the panel is down, as the system's own do.
    @objc func settlePanel(_ sender: Any?) { StatusItem.highlight(quick.isOpen) }

    /// Shows the core's menu under the item, for a right-click. The menu is the
    /// sender. It runs from the run loop, not from the main queue the core sent
    /// this on: a menu holds the thread while it shows, and the queue has to
    /// keep moving for its entries to stay current.
    @objc func showQuantMenu(_ sender: Any?) {
        guard let sent = sender as? NSMenu else { return }
        // The block below runs on the main thread, so the menu never leaves it.
        nonisolated(unsafe) let menu = sent
        quick.close()
        RunLoop.main.perform {
            MainActor.assumeIsolated {
                let item = StatusItem.frame
                let below = item.map { NSPoint(x: $0.minX, y: $0.minY - 4) } ?? NSEvent.mouseLocation
                StatusItem.highlight(true)
                menu.popUp(positioning: nil, at: below, in: nil)
                StatusItem.highlight(false)
            }
        }
    }

    /// Quits, for the panel and the core's menu. The core asks from the main
    /// queue, and quitting waits for the guests, which close on that queue, so
    /// it starts from the run loop instead.
    @objc func quitQuant(_ sender: Any?) {
        RunLoop.main.perform { MainActor.assumeIsolated { NSApp.terminate(nil) } }
    }

    /// Shows the window, creating it and its guest the first time. The core
    /// sends this action when "Open whelmo…" is chosen, or to ask for the
    /// passphrase.
    @objc func openQuant(_ sender: Any?) {
        quick.close()
        guard let window = window ?? makeWindow() else { return }
        // First, so the window comes forward as a Dock app's does.
        NSApp.setActivationPolicy(.regular)
        if !window.isVisible, !window.isMiniaturized { window.center() }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    /// A view of the app, with a guest of its own.
    private func makeGuest() -> LeptosKitMacViewController? {
        do {
            guard let url = Bundle.main.url(forResource: "app", withExtension: "wasm") else {
                throw CocoaError(.fileNoSuchFile)
            }
            return try LeptosKitMacViewController(
                wasm: Data(contentsOf: url), register: GeneratedPlugins.register
            )
        } catch {
            fail(error, title: "whelmo couldn't open its window")
            return nil
        }
    }

    private func makeWindow() -> NSWindow? {
        guard let controller = makeGuest() else { return nil }
        self.controller = controller
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: Self.windowSize),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: true
        )
        window.title = Self.windowTitle
        // The title bar blends into the page instead of drawing a grey band
        // above it. The window follows the app's appearance, which quant_service
        // sets when the person picks light or dark in whelmo.
        window.titlebarAppearsTransparent = true
        window.backgroundColor = Self.windowColor
        window.contentMinSize = Self.minimumWindowSize
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.contentViewController = controller
        window.setContentSize(Self.windowSize)
        self.window = window
        installMenu()
        return window
    }

    private func fail(_ error: Error, title: String) {
        NSLog("quant: %@", error.localizedDescription)
        let alert = NSAlert(error: error)
        alert.messageText = title
        alert.runModal()
    }

    /// Closing hides the window and leaves whelmo in the menu bar, out of the
    /// Dock. Its guest stays loaded: freeing it would not give the memory back,
    /// and reopening is then instant.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if Self.isPreview { return true }
        sender.orderOut(nil)
        NSApp.setActivationPolicy(.accessory)
        return false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        openQuant(nil)
        return false
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        Self.isPreview
    }

    /// Quitting closes the guests, then the core, which ends the owner session.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !terminating else { return .terminateNow }
        terminating = true
        let guests = [controller, quick.controller].compactMap { $0 }
        Task { @MainActor in
            for guest in guests {
                do { try await guest.closeAndWait() } catch {
                    NSLog("quant: closing: %@", error.localizedDescription)
                }
            }
            if !Self.isPreview { quantDesktopStop() }
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    /// The menus beside the Apple menu while the window is open, with the key
    /// equivalents its text fields need. They are installed with the window, not
    /// at launch: AppKit fills an Edit menu with Writing Tools, AutoFill, and
    /// Dictation, which load several hundred frameworks.
    private func installMenu() {
        let menu = NSMenu()
        let appItem = NSMenuItem()
        let app = NSMenu()
        let name = Self.windowTitle
        app.addItem(
            withTitle: "About \(name)", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
            keyEquivalent: ""
        )
        app.addItem(.separator())
        if Self.isPreview {
            app.addItem(withTitle: "Quick Panel", action: #selector(togglePanel(_:)), keyEquivalent: "p")
            app.addItem(.separator())
        }
        app.addItem(withTitle: "Hide \(name)", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(.separator())
        app.addItem(withTitle: "Quit \(name)", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = app
        menu.addItem(appItem)

        let editItem = NSMenuItem()
        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(.separator())
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = edit
        menu.addItem(editItem)

        let windowItem = NSMenuItem()
        let window = NSMenu(title: "Window")
        window.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        window.addItem(
            withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m"
        )
        window.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        windowItem.submenu = window
        menu.addItem(windowItem)
        NSApp.mainMenu = menu
        NSApp.windowsMenu = window
    }
}

/// The item in the menu bar, which the core owns. AppKit gives each item a
/// window of its own, and that window says where the item is.
@MainActor
enum StatusItem {
    static var window: NSWindow? {
        let items = NSApp.windows.filter { String(describing: type(of: $0)).contains("StatusBarWindow") }
        // With several displays there may be one on each. The one in use is
        // under the pointer.
        return items.first { $0.frame.contains(NSEvent.mouseLocation) } ?? items.first
    }

    static var frame: NSRect? { window?.frame }

    static func highlight(_ on: Bool) {
        guard let root = window?.contentView else { return }
        button(in: root)?.highlight(on)
    }

    private static func button(in view: NSView) -> NSButton? {
        (view as? NSButton) ?? view.subviews.lazy.compactMap(button).first
    }
}

/// The widget on the desktop. The core draws it and knows what its buttons do;
/// this hands the picture to the system and the presses back. A build without
/// widgets, such as the preview or the Mac App Store's, has no host to ask.
@MainActor
enum DesktopWidget {
    #if canImport(LeptosKitHomeWidgets)
    private static let host = LeptosKitWidgetHost()

    static func start() {
        guard let host else { return }
        // Only ever called on the main thread, where the core lives.
        quantDesktopWidget { bytes, count in
            let picture = Data(bytes: bytes, count: count)
            MainActor.assumeIsolated { DesktopWidget.show(picture) }
        }
        Task {
            do {
                while true {
                    let press = try await host.nextPress()
                    let age = min(max(0, -press.at.timeIntervalSinceNow), 86_400)
                    quantDesktopWidgetPress(press.button, UInt32(age))
                }
            } catch {
                NSLog("quant: the widget's buttons stopped working: %@", error.localizedDescription)
            }
        }
    }

    private static func show(_ picture: Data) {
        do { try host?.publish(picture) } catch {
            NSLog("quant: the widget was not updated: %@", error.localizedDescription)
        }
    }
    #else
    static func start() {}
    #endif
}

/// The quick panel: a small view of the app that slides down from the menu bar
/// and goes away with the next click elsewhere. It takes the keyboard without
/// bringing the app forward, so the app in use stays in use.
@MainActor
final class QuickPanel {
    fileprivate static let title = "whelmo quick panel"
    private static let size = NSSize(width: 360, height: 616)
    /// From the menu bar to the panel's top edge, and from the screen's side.
    private static let gap: CGFloat = 6
    private static let margin: CGFloat = 8
    private static let radius: CGFloat = 16
    private static let down: TimeInterval = 0.24
    private static let away: TimeInterval = 0.14

    private let makeGuest: () -> LeptosKitMacViewController?
    private(set) var controller: LeptosKitMacViewController?
    private(set) var isOpen = false
    private var panel: DropPanel?
    private var sheet: NSView?
    private var watches: [Any] = []
    private var observers: [NSObjectProtocol] = []

    init(makeGuest: @escaping () -> LeptosKitMacViewController?) {
        self.makeGuest = makeGuest
    }

    func toggle() {
        if isOpen { close() } else { open() }
    }

    private func open() {
        guard let panel = panel ?? makePanel() else { return }
        let frame = Self.frame()
        // The screen may be another one than last time, and a shorter one.
        sheet?.frame = NSRect(x: 0, y: 0, width: frame.width, height: frame.height - Self.gap)
        isOpen = true
        quantDesktopPanel(true)
        // Rolled up against the menu bar, it unrolls to its full height. What
        // it holds hangs from its lower edge, so it slides out from under the
        // bar rather than being uncovered in place.
        let still = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if !panel.isVisible {
            panel.alphaValue = 0
            panel.setFrame(still ? frame : Self.rolledUp(frame), display: true)
        }
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(nil)
        StatusItem.highlight(true)
        NSAnimationContext.runAnimationGroup { context in
            context.duration = still ? Self.away : Self.down
            context.timingFunction = CAMediaTimingFunction(controlPoints: 0.2, 0.9, 0.3, 1)
            panel.animator().alphaValue = 1
            panel.animator().setFrame(frame, display: true)
        } completionHandler: {
            MainActor.assumeIsolated { panel.invalidateShadow() }
        }
        watch()
    }

    func close() {
        guard isOpen, let panel else { return }
        isOpen = false
        unwatch()
        quantDesktopPanel(false)
        StatusItem.highlight(false)
        let still = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Self.away
            context.timingFunction = CAMediaTimingFunction(name: .easeIn)
            panel.animator().alphaValue = 0
            if !still { panel.animator().setFrame(Self.rolledUp(panel.frame), display: true) }
        } completionHandler: { [weak self] in
            MainActor.assumeIsolated {
                // It may have been opened again meanwhile.
                if self?.isOpen == false { panel.orderOut(nil) }
            }
        }
    }

    /// Under the item and inside its screen, or in the screen's corner when
    /// there is no item to hang from.
    private static func frame() -> NSRect {
        let item = StatusItem.frame
        let screen = item.flatMap { item in NSScreen.screens.first { $0.frame.intersects(item) } }
            ?? NSScreen.main
        let room = screen?.visibleFrame ?? NSRect(origin: .zero, size: size)
        let top = item?.minY ?? room.maxY
        let height = min(size.height + gap, top - room.minY - margin)
        let wanted = item.map { $0.midX - size.width / 2 } ?? room.maxX
        let left = max(room.minX + margin, min(wanted, room.maxX - size.width - margin))
        return NSRect(x: left.rounded(), y: top - height, width: size.width, height: height)
    }

    private static func rolledUp(_ frame: NSRect) -> NSRect {
        let height = frame.height / 3
        return NSRect(x: frame.minX, y: frame.maxY - height, width: frame.width, height: height)
    }

    private func makePanel() -> DropPanel? {
        guard let controller = makeGuest() else { return nil }
        self.controller = controller
        let frame = Self.frame()
        let panel = DropPanel(
            contentRect: frame, styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered, defer: true
        )
        panel.title = Self.title
        panel.level = .popUpMenu
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.animationBehavior = .none
        panel.dismiss = { [weak self] in self?.close() }

        let size = NSSize(width: frame.width, height: frame.height - Self.gap)
        let sheet = NSView(frame: NSRect(origin: .zero, size: size))
        sheet.wantsLayer = true
        sheet.layer?.cornerRadius = Self.radius
        sheet.layer?.cornerCurve = .continuous
        sheet.layer?.masksToBounds = true
        let glass = NSVisualEffectView()
        glass.material = .popover
        glass.blendingMode = .behindWindow
        glass.state = .active
        glass.maskImage = Self.rounded(Self.radius)
        let guest = controller.view
        for view in [glass, PanelTint(radius: Self.radius), guest] {
            view.frame = sheet.bounds
            view.autoresizingMask = [.width, .height]
            sheet.addSubview(view)
        }
        guest.layer?.backgroundColor = .clear
        let root = NSView(frame: NSRect(origin: .zero, size: frame.size))
        // The sheet keeps its size and its place above the lower edge while
        // the window unrolls.
        sheet.autoresizingMask = [.width, .maxYMargin]
        root.addSubview(sheet)
        self.sheet = sheet
        panel.contentView = root
        self.panel = panel
        return panel
    }

    /// A stretchable rounded box, which cuts the material and the shadow.
    private static func rounded(_ radius: CGFloat) -> NSImage {
        let side = radius * 2 + 1
        let image = NSImage(size: NSSize(width: side, height: side), flipped: false) { box in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: box, xRadius: radius, yRadius: radius).fill()
            return true
        }
        image.capInsets = NSEdgeInsets(top: radius, left: radius, bottom: radius, right: radius)
        image.resizingMode = .stretch
        return image
    }

    /// Goes away with a click anywhere else, Escape, another app or another
    /// Space. A click on the item is left to the item, which closes it.
    private func watch() {
        unwatch()
        let clicks: NSEvent.EventTypeMask = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        let elsewhere = NSEvent.addGlobalMonitorForEvents(matching: clicks) { [weak self] _ in
            MainActor.assumeIsolated { self?.close() }
        }
        let here = NSEvent.addLocalMonitorForEvents(matching: clicks) { [weak self] event in
            MainActor.assumeIsolated {
                guard let self, let window = event.window else { return }
                if window !== self.panel, window !== StatusItem.window, window.parent !== self.panel {
                    self.close()
                }
            }
            return event
        }
        watches = [elsewhere, here].compactMap { $0 }

        let workspace = NSWorkspace.shared.notificationCenter
        observers = [
            workspace.addObserver(
                forName: NSWorkspace.activeSpaceDidChangeNotification, object: nil, queue: .main
            ) { [weak self] _ in MainActor.assumeIsolated { self?.close() } },
            workspace.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main
            ) { [weak self] notification in
                // The Touch ID sheet is an app too, but not one in the Dock.
                let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
                guard app?.activationPolicy == .regular else { return }
                MainActor.assumeIsolated { self?.close() }
            }
        ]
    }

    private func unwatch() {
        watches.forEach(NSEvent.removeMonitor)
        watches = []
        observers.forEach(NSWorkspace.shared.notificationCenter.removeObserver)
        observers = []
    }
}

/// A borderless panel that can still be typed in.
@MainActor
final class DropPanel: NSPanel {
    var dismiss: (() -> Void)?
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    /// Escape reaches the panel only when nothing in it wants the key.
    override func cancelOperation(_ sender: Any?) { dismiss?() }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == Self.escape { dismiss?() } else { super.keyDown(with: event) }
    }

    /// The usual editing keys. A menu normally carries them, and an app that
    /// has only opened its panel has none.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if super.performKeyEquivalent(with: event) { return true }
        guard event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command else { return false }
        switch event.charactersIgnoringModifiers {
        case "x": return NSApp.sendAction(#selector(NSText.cut(_:)), to: nil, from: self)
        case "c": return NSApp.sendAction(#selector(NSText.copy(_:)), to: nil, from: self)
        case "v": return NSApp.sendAction(#selector(NSText.paste(_:)), to: nil, from: self)
        case "a": return NSApp.sendAction(#selector(NSText.selectAll(_:)), to: nil, from: self)
        case "w":
            dismiss?()
            return true
        default: return false
        }
    }

    private static let escape: UInt16 = 53
}

/// whelmo's own colour over the panel's material: thin enough to feel like
/// part of the menu bar, and dense enough to read on over any wallpaper.
@MainActor
final class PanelTint: NSView {
    private static let density: CGFloat = 0.84
    private let radius: CGFloat

    init(radius: CGFloat) {
        self.radius = radius
        super.init(frame: .zero)
        wantsLayer = true
    }

    required init?(coder: NSCoder) { nil }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        // A material under the text lowers its contrast, so the panel is solid
        // for anyone who asked for that.
        let solid = NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = MacApp.windowColor.withAlphaComponent(solid ? 1 : Self.density).cgColor
            layer?.borderColor = NSColor.separatorColor.cgColor
        }
        layer?.borderWidth = 1
        layer?.cornerRadius = radius
        layer?.cornerCurve = .continuous
    }
}

/// A development aid: with `QUANT_SNAPSHOT=<directory>` set, the app draws
/// its own windows into PNGs there: the menu-bar menu, then the "Open Quant"
/// window on each section. It draws in-process, so it needs no Screen
/// Recording permission. Without the variable, none of this runs.
///
/// `QUANT_SNAPSHOT_STEPS` replaces the default walk with `;`-separated steps:
/// `press:<button>`, `capture:<name>`, `menu` (open and draw the menu-bar
/// menu), `panel` (drop the quick panel down, or put it away), and `unlock`
/// (type `QUANT_SNAPSHOT_UNLOCK`, a scratch vault's passphrase, and press
/// Unlock).
@MainActor
enum Snapshots {
    private static var directory: URL?
    private static var count = 0
    private static let environment = ProcessInfo.processInfo.environment
    private static let defaultSteps =
        "capture:status;press:Saved moments;capture:moments;press:Agents;capture:agents;"
        + "press:Audit;capture:audit"

    static func startIfAsked(_ app: MacApp) {
        guard let path = environment["QUANT_SNAPSHOT"], !path.isEmpty else { return }
        if let appearance = environment["QUANT_SNAPSHOT_APPEARANCE"] {
            NSApp.appearance = NSAppearance(named: appearance == "light" ? .aqua : .darkAqua)
        }
        let directory = URL(fileURLWithPath: path, isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        self.directory = directory
        let delay = Double(environment["QUANT_SNAPSHOT_DELAY"] ?? "") ?? 4
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
            if MacApp.isPreview {
                run(steps())
                return
            }
            openMenu()
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) {
                app.openQuant(nil)
                run(steps())
            }
        }
    }

    private static func steps() -> [() -> Void] {
        let script = environment["QUANT_SNAPSHOT_STEPS"] ?? defaultSteps
        return script.split(separator: ";").map { step in
            let parts = step.split(separator: ":", maxSplits: 1).map(String.init)
            let argument = parts.count > 1 ? parts[1] : ""
            switch parts.first ?? "" {
            case "press": return { press(argument) }
            case "capture": return { capture(argument) }
            case "menu": return { openMenu() }
            case "panel": return { NSApp.sendAction(#selector(MacApp.togglePanel(_:)), to: nil, from: nil) }
            case "unlock":
                return {
                    enter(environment["QUANT_SNAPSHOT_UNLOCK"] ?? "")
                    press("Unlock")
                }
            default: return { NSLog("quant snapshot: unknown step %@", String(step)) }
            }
        }
    }

    private static func run(_ steps: [() -> Void]) {
        guard let step = steps.first else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
            step()
            run(Array(steps.dropFirst()))
        }
    }

    private static func views(_ root: NSView) -> [NSView] {
        [root] + root.subviews.flatMap(views)
    }

    private static func windowViews() -> [NSView] {
        NSApp.windows.filter { $0.title == MacApp.windowTitle }.compactMap(\.contentView).flatMap(views)
    }

    private static func press(_ title: String) {
        let button = windowViews().compactMap { $0 as? NSButton }.first {
            $0.title == title || $0.title.hasSuffix(" \(title)")
        }
        guard let button else { return NSLog("quant snapshot: no %@ button", title) }
        button.performClick(nil)
    }

    private static func enter(_ text: String) {
        guard let field = windowViews().compactMap({ $0 as? NSSecureTextField }).first else {
            return NSLog("quant snapshot: no passphrase field")
        }
        field.stringValue = text
        let delegate = field.delegate
        delegate?.controlTextDidChange?(
            Notification(name: NSControl.textDidChangeNotification, object: field)
        )
    }

    /// Right-clicks the status item, captures the menu while it tracks, then closes it.
    private static func openMenu() {
        guard let statusWindow = NSApp.windows.first(where: {
            String(describing: type(of: $0)).contains("StatusBarWindow")
        }), let button = statusWindow.contentView else {
            NSLog("quant snapshot: no status item")
            return
        }
        capture("menubar-item", view: button)
        let timer = Timer(timeInterval: 1.0, repeats: false) { _ in
            MainActor.assumeIsolated {
                for window in NSApp.windows where window.isVisible && window !== statusWindow {
                    let name = String(describing: type(of: window))
                    if name.contains("Menu"), let view = window.contentView {
                        capture("menu", view: view)
                    }
                }
                let escape = NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                    windowNumber: 0, context: nil, characters: "\u{1b}",
                    charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: 53
                )
                if let escape { NSApp.postEvent(escape, atStart: false) }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        let point = NSPoint(x: button.bounds.midX, y: button.bounds.midY)
        let location = button.convert(point, to: nil)
        for type in [NSEvent.EventType.rightMouseDown, .rightMouseUp] {
            if let event = NSEvent.mouseEvent(
                with: type, location: location, modifierFlags: [], timestamp: 0,
                windowNumber: statusWindow.windowNumber, context: nil, eventNumber: 0,
                clickCount: 1, pressure: 1
            ) {
                NSApp.postEvent(event, atStart: false)
            }
        }
    }

    static func capture(_ name: String, view: NSView? = nil) {
        guard let directory else { return }
        // The panel covers the window while it is down. Neither has the
        // keyboard on a locked screen, so it is not only looked for there.
        let shown = [QuickPanel.title, MacApp.windowTitle].lazy.compactMap { title in
            NSApp.windows.first { $0.isVisible && $0.title == title }
        }.first
        guard let view = view ?? NSApp.keyWindow?.contentView ?? shown?.contentView else {
            NSLog("quant snapshot: nothing to draw for %@", name)
            return
        }
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        count += 1
        let url = directory.appendingPathComponent(String(format: "%02d-%@.png", count, name))
        do {
            try bitmap.representation(using: .png, properties: [:])?.write(to: url)
            NSLog("quant snapshot: %@", url.path)
        } catch {
            NSLog("quant snapshot: %@", error.localizedDescription)
        }
    }
}
