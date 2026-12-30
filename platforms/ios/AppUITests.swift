import XCTest

@MainActor
final class AppUITests: XCTestCase {
    private static let launchTimeout: TimeInterval = 60
    private static let stepTimeout: TimeInterval = 20

    /// A syntactically valid `quant://link` whose address refuses connections.
    /// The certificate is never reached, so accepting it reaches the paired
    /// screen with the vault out of reach; no phone is enrolled.
    private static let syntheticLink = URL(
        string: "quant://link?addr=127.0.0.1:1&fp=" + String(repeating: "0", count: 64)
    )!
    private static let relayLink = URL(
        string: "quant://link?relay=wss%3A%2F%2Frelay.example&rid=abcdefghijklmnopqrstuvwxyz&fp="
            + String(repeating: "0", count: 64)
    )!

    /// A fresh phone cannot collect, browse Vault, or Ask until it pairs, and
    /// opt-in grants stay unrequested. Opening a link only offers review, warm
    /// or cold, and never connects on its own.
    ///
    /// Run on an empty dedicated simulator with the test bundle identity;
    /// XCTest preserves an earlier install's state.
    func testFreshPhoneAndUnreachableVault() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()

        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.launchTimeout),
            "A fresh phone did not open on the unpaired welcome screen"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(app.buttons["Connect to my vault"].exists)
        XCTAssertTrue(app.buttons["Explore sample vault"].exists)

        // The paired navigation and every companion capability are absent
        // before pairing: Collect, Vault, and Ask cannot be reached yet.
        XCTAssertFalse(app.buttons["Phone tab"].exists)
        XCTAssertFalse(app.buttons["Vault tab"].exists)
        XCTAssertFalse(app.buttons["Ask tab"].exists)
        XCTAssertFalse(app.buttons["Collect on this phone"].exists)
        XCTAssertFalse(app.staticTexts["View stats on this phone"].exists)
        XCTAssertFalse(app.staticTexts["Ask your approved agents"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)
        XCTAssertFalse(app.buttons["Allow all the time"].exists)

        // Pairing is manual and asks for nothing else: the link field, a
        // Connect action, and no grant or pairing code before a request.
        app.buttons["Connect to my vault"].tap()
        XCTAssertTrue(
            app.staticTexts["STEP 1 OF 2"].waitForExistence(timeout: Self.stepTimeout),
            "The pairing screen did not open"
        )
        XCTAssertTrue(app.staticTexts["Connect to your vault"].exists)
        XCTAssertTrue(app.textFields["Pairing link"].exists)
        XCTAssertTrue(
            app.buttons["Connect"].waitForExistence(timeout: Self.stepTimeout),
            "The Connect button did not appear after the startup recovery check"
        )
        XCTAssertFalse(app.staticTexts["STEP 2 OF 2"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)
        app.buttons["Connect"].tap()
        XCTAssertTrue(app.staticTexts["Paste a pairing link first. Desktop whelmo makes one under Devices."]
            .waitForExistence(timeout: Self.stepTimeout))

        // The field keeps every letter typed into it, and can be emptied again.
        let link = app.textFields["Pairing link"]
        link.tap()
        for typed in ["q", "qu", "qua", "quan", "quant"] {
            // One letter at a time, at the speed of a person: leptoskit 0.5.1 drops letters typed
            // before the app has answered the last one. Type the word in one go after the next release.
            link.typeText(String(typed.suffix(1)))
            wait(for: [expectation(for: NSPredicate(format: "value == %@", typed), evaluatedWith: link)],
                timeout: Self.stepTimeout)
        }
        for remaining in ["quan", "qua", "qu", "q", ""] {
            link.typeText(XCUIKeyboardKey.delete.rawValue)
            wait(for: [expectation(
                for: NSPredicate(format: "value == %@", remaining), evaluatedWith: link
            )], timeout: Self.stepTimeout)
        }
        // The hint is a separate aria-hidden label, not a native placeholder, so an
        // empty field reports an empty value rather than placeholder text.
        XCTAssertEqual(link.value as? String, "", "The field could not be emptied")
        app.buttons["Back"].tap()
        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertFalse(app.buttons["Phone tab"].exists)

        // A link opened while the app is running is reviewable only. Nothing
        // is sent, no pairing starts, and no grant is requested.
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout),
            "A warm link did not show the review card"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label CONTAINS %@", "127.0.0.1:1")
            ).firstMatch.exists,
            "The review card did not name the vault the link points to"
        )
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
        XCTAssertFalse(app.staticTexts["STEP 1 OF 2"].exists)
        XCTAssertFalse(app.staticTexts["STEP 2 OF 2"].exists)
        XCTAssertFalse(
            app.buttons["Phone tab"].waitForExistence(timeout: 2),
            "Opening a link started pairing without tapping Connect"
        )
        XCTAssertFalse(app.buttons["Allow location"].exists)
        app.buttons["Not now"].tap()
        XCTAssertFalse(app.staticTexts["Connect to this vault?"].exists)
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
        XCTAssertFalse(app.buttons["Phone tab"].exists)

        app.open(Self.relayLink)
        XCTAssertTrue(app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout))
        XCTAssertTrue(app.staticTexts.matching(
            NSPredicate(format: "label CONTAINS %@", "through the relay at relay.example")
        ).firstMatch.exists)
        app.buttons["Not now"].tap()

        // The app retains the unreachable link without enrolling this phone.
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout)
        )
        waitForLaunchAnimation(app)
        confirmInviteConnection(in: app)
        XCTAssertTrue(
            app.buttons["Phone tab"].waitForExistence(timeout: 60),
            "The phone did not reach the out-of-reach screen"
        )
        XCTAssertTrue(app.staticTexts["Your vault is out of reach"].exists)
        XCTAssertTrue(app.buttons["Collect on this phone"].exists)
        XCTAssertFalse(app.buttons["Explore sample vault"].exists)
        XCTAssertFalse(app.staticTexts["SAMPLE DATA"].exists)

        // Vault and Ask are opt-in. Before a grant each shows its access
        // request, not data, and neither asks for collection permissions.
        app.buttons["Vault tab"].tap()
        XCTAssertTrue(
            app.staticTexts["View stats on this phone"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertTrue(app.buttons["Request access"].exists)
        XCTAssertTrue(app.buttons["Select stats access"].exists)
        XCTAssertFalse(app.buttons["24 hours"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)

        app.buttons["Ask tab"].tap()
        XCTAssertTrue(
            app.staticTexts["Ask your approved agents"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertTrue(app.buttons["Request access"].exists)
        XCTAssertTrue(app.buttons["Select Ask agents"].exists)
        XCTAssertFalse(app.textFields["Question for selected agent"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)

        // Returning to Collect leaves collection and its controls in place.
        app.buttons["Phone tab"].tap()
        XCTAssertTrue(
            app.buttons["Collect on this phone"].waitForExistence(timeout: Self.stepTimeout)
        )
        XCTAssertTrue(app.staticTexts["What this phone records"].exists)

        // A cold launch by link, while a link is saved, still only reviews the
        // link: it never replaces the vault or connects by itself.
        app.terminate()
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to another vault?"]
                .waitForExistence(timeout: Self.launchTimeout),
            "A cold link did not show the replacement review card"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label CONTAINS %@", "This phone is already connected")
            ).firstMatch.exists,
            "The replacement review card did not explain what connecting would change"
        )
        XCTAssertTrue(app.staticTexts["Your vault is out of reach"].exists)
        XCTAssertFalse(app.staticTexts["STEP 2 OF 2"].exists)
        app.buttons["Not now"].tap()
        XCTAssertTrue(app.staticTexts["Your vault is out of reach"].exists)
        app.buttons["Use another link"].tap()
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"]
            .waitForExistence(timeout: Self.stepTimeout))
    }

    /// Any unpaired phone can enter the clearly labelled, read-only Sample
    /// vault from Welcome, inspect fictional Vault stats and Sample Ask, and
    /// return cleanly to the actual unpaired state without pairing, grants, or
    /// network activity.
    func testSampleVaultFromWelcomeAndExit() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()

        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.launchTimeout),
            "An unpaired phone did not open on the welcome screen"
        )
        waitForLaunchAnimation(app)
        XCTAssertTrue(app.buttons["Explore sample vault"].exists)
        keepPicture("Welcome")
        app.buttons["Explore sample vault"].tap()

        XCTAssertTrue(
            app.staticTexts["SAMPLE DATA"].waitForExistence(timeout: Self.stepTimeout),
            "Sample vault did not show its fictional data badge"
        )
        XCTAssertTrue(app.staticTexts["SAMPLE VAULT · READ-ONLY"].exists)
        XCTAssertTrue(app.buttons["Exit sample vault"].exists)
        XCTAssertTrue(app.buttons["Sample Vault tab"].exists)
        XCTAssertTrue(app.buttons["Sample Ask tab"].exists)

        // Paired tabs, collection, permission, and live companion controls
        // remain absent in Sample vault.
        XCTAssertFalse(app.buttons["Phone tab"].exists)
        XCTAssertFalse(app.buttons["Vault tab"].exists)
        XCTAssertFalse(app.buttons["Ask tab"].exists)
        XCTAssertFalse(app.buttons["Collect on this phone"].exists)
        XCTAssertFalse(app.buttons["Allow location"].exists)
        XCTAssertFalse(app.buttons["Manage access"].exists)
        XCTAssertFalse(app.buttons["Refresh"].exists)

        // Populated fictional Vault supports range switching and stream detail
        // completely offline.
        XCTAssertTrue(app.staticTexts["Heart rate"].waitForExistence(timeout: Self.stepTimeout))
        XCTAssertTrue(app.staticTexts["Range: Sample day 08:00 – Sample day 20:00"].exists)
        keepPicture("Sample vault")
        app.buttons["Show past 7 days"].tap()
        XCTAssertTrue(
            app.staticTexts["Range: Sample Mon 08:00 – Sample Sun 20:00"]
                .waitForExistence(timeout: Self.stepTimeout)
        )
        app.buttons["Open Heart rate detail"].tap()
        XCTAssertTrue(
            app.staticTexts["Mean 66 bpm · Min 52 bpm · Max 124 bpm"]
                .waitForExistence(timeout: Self.stepTimeout)
        )
        keepPicture("Sample heart rate")
        app.buttons["All streams"].tap()
        XCTAssertTrue(app.staticTexts["Focus"].waitForExistence(timeout: Self.stepTimeout))

        // Sample Ask shows prewritten fictional replies with no live composer.
        app.buttons["Sample Ask tab"].tap()
        XCTAssertTrue(app.staticTexts["Sample Ask"].waitForExistence(timeout: Self.stepTimeout))
        XCTAssertTrue(app.staticTexts["Read-only sample"].exists)
        XCTAssertTrue(app.staticTexts["Sample Health Coach"].exists)
        XCTAssertTrue(
            app.staticTexts.matching(
                NSPredicate(format: "label == %@", "SAMPLE REPLY")
            ).firstMatch.exists
        )
        XCTAssertFalse(app.textFields["Question for selected agent"].exists)
        XCTAssertFalse(app.buttons["Send question"].exists)
        keepPicture("Sample Ask")

        // Exiting Sample vault returns directly to the actual unpaired Welcome
        // screen.
        app.buttons["Exit sample vault"].tap()
        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.stepTimeout),
            "Exiting Sample vault did not return to Welcome"
        )
        XCTAssertTrue(app.buttons["Connect to my vault"].exists)
        XCTAssertFalse(app.staticTexts["SAMPLE DATA"].exists)
        XCTAssertFalse(app.buttons["Sample Vault tab"].exists)
        XCTAssertFalse(app.buttons["Phone tab"].exists)

        // Re-entering resets cleanly, and a warm inbound quant://link exits
        // Sample vault to show the real review card without connecting.
        app.buttons["Explore sample vault"].tap()
        XCTAssertTrue(
            app.staticTexts["Range: Sample day 08:00 – Sample day 20:00"]
                .waitForExistence(timeout: Self.stepTimeout)
        )
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout),
            "An inbound link while in Sample vault did not show the review card"
        )
        waitForLaunchAnimation(app)
        XCTAssertFalse(app.staticTexts["SAMPLE DATA"].exists)
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
        app.buttons["Not now"].tap()
        XCTAssertFalse(app.staticTexts["Connect to this vault?"].exists)
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"].exists)
    }

    /// Auto follows the phone, and Light or Dark stays as chosen when whelmo
    /// is opened again, whichever of the two the phone itself uses. Each page is
    /// kept as a picture in the result bundle.
    ///
    /// Runs last: a failure here can leave the phone connected.
    func testZAppearanceIsKept() {
        continueAfterFailure = false
        let app = XCUIApplication()
        app.launch()
        XCTAssertTrue(
            app.staticTexts["YOUR PRIVATE MEMORY"].waitForExistence(timeout: Self.launchTimeout),
            "An unpaired phone did not open on the welcome screen"
        )
        waitForLaunchAnimation(app)
        app.open(Self.syntheticLink)
        XCTAssertTrue(
            app.staticTexts["Connect to this vault?"].waitForExistence(timeout: Self.stepTimeout)
        )
        waitForLaunchAnimation(app)
        confirmInviteConnection(in: app)
        XCTAssertTrue(app.buttons["Phone tab"].waitForExistence(timeout: 60))

        // The choice outlives the app on a phone, so an earlier run can leave one.
        choose("Auto", in: app)
        let phoneIsLight = screenIsLight()
        for choice in ["Dark", "Light"] {
            choose(choice, in: app)
            waitForScreen(light: choice == "Light", "\(choice) did not change the screen")
            for tab in ["Vault", "Ask", "Phone"] {
                app.buttons["\(tab) tab"].tap()
                XCTAssertEqual(screenIsLight(), choice == "Light", "\(tab) was not \(choice)")
                keepPicture("\(tab), \(choice)")
            }

            // `launch()` terminates any running instance before starting a new process,
            // so this remains a cold restart without a separate terminate race.
            app.launch()
            XCTAssertTrue(
                app.buttons["Phone tab"].waitForExistence(timeout: Self.launchTimeout),
                "The phone did not open on its own screen"
            )
            waitForLaunchAnimation(app)
            waitForScreen(light: choice == "Light", "\(choice) was not kept")
        }

        choose("Auto", in: app)
        waitForScreen(light: phoneIsLight, "Auto did not follow the phone")

        let another = app.buttons["Use another link"]
        scroll(to: another, in: app) { app.swipeDown() }
        another.tap()
        XCTAssertTrue(app.staticTexts["YOUR PRIVATE MEMORY"]
            .waitForExistence(timeout: Self.stepTimeout))
    }

    /// Picks a choice on the Appearance card, the last one on the Phone page.
    private func choose(_ choice: String, in app: XCUIApplication) {
        let button = app.buttons[choice]
        scroll(to: button, in: app) { app.swipeUp() }
        button.tap()
        let chosen = expectation(
            for: NSPredicate(format: "isSelected == true"), evaluatedWith: app.buttons[choice]
        )
        wait(for: [chosen], timeout: Self.stepTimeout)
    }

    private func scroll(to element: XCUIElement, in app: XCUIApplication, by swipe: () -> Void) {
        XCTAssertTrue(element.waitForExistence(timeout: Self.stepTimeout))
        for _ in 0..<12 where !element.isHittable { swipe() }
        XCTAssertTrue(element.isHittable, "\(element) could not be scrolled into view")
    }

    private func waitForScreen(light: Bool, _ message: String) {
        let end = Date().addingTimeInterval(Self.stepTimeout)
        while screenIsLight() != light, Date() < end {
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        }
        XCTAssertEqual(screenIsLight(), light, message)
    }

    /// Whether the background is light, from a strip down the left edge, which
    /// no card reaches.
    private func screenIsLight() -> Bool {
        guard let screen = XCUIScreen.main.screenshot().image.cgImage,
              let strip = screen.cropping(to: CGRect(
                  x: 0, y: screen.height / 4, width: 6, height: screen.height / 2
              ))
        else {
            XCTFail("The screen could not be read")
            return false
        }
        var pixel = [UInt8](repeating: 0, count: 4)
        pixel.withUnsafeMutableBytes { bytes in
            let context = CGContext(
                data: bytes.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )
            context?.draw(strip, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }
        return pixel[0...2].reduce(0) { $0 + Int($1) } > 3 * 128
    }

    private func keepPicture(_ name: String) {
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    private func confirmInviteConnection(in app: XCUIApplication) {
        let connect = app.buttons["Connect to the vault in the link"]
        XCTAssertTrue(
            connect.waitForExistence(timeout: Self.stepTimeout),
            "The invite Connect button did not appear"
        )
        connect.tap()
    }

    /// The launch animation covers the screen for a moment. Its wordmark is
    /// reachable before the screen beneath it, so wait until it has cleared
    /// before tapping a control it would otherwise receive.
    private func waitForLaunchAnimation(_ app: XCUIApplication) {
        let splash = app.staticTexts["Your life, measured. Yours alone."]
        if splash.exists {
            XCTAssertTrue(
                splash.waitForNonExistence(timeout: 10),
                "The launch animation did not clear"
            )
        }
    }
}
