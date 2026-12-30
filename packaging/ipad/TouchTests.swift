import XCTest

final class TouchTests: XCTestCase {
#if SMR_MULTIPLAYER
    func testMultiplayerLobby() {
        continueAfterFailure = false
        let app = XCUIApplication()
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launchArguments = ["--multiplayer"]
        app.launch()
        let board = app.otherElements["railroad"]
        XCTAssertTrue(board.waitForExistence(timeout: 90))
        let lobby = NSPredicate(format: "value CONTAINS 'Host game' AND value CONTAINS 'Paste invite'")
        let ready = XCTNSPredicateExpectation(predicate: lobby, object: board)
        XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 30), .completed)
        board.coordinate(withNormalizedOffset: CGVector(dx: 0.285, dy: 0.625)).tap()
        let connected = NSPredicate(format: "value CONTAINS 'waiting for players'")
        let host = XCTNSPredicateExpectation(predicate: connected, object: board)
        XCTAssertEqual(XCTWaiter.wait(for: [host], timeout: 60), .completed)
        let capture = XCTAttachment(screenshot: app.screenshot())
        capture.lifetime = .keepAlways
        add(capture)
    }
#endif

    func testBuildRouteAndSave() {
        continueAfterFailure = false
        let app = XCUIApplication()
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launchEnvironment["SMR_IPAD_TEST"] = "1"
        app.launchArguments = ["--scenario", "US_East", "--ai", "0", "--city", "Dover",
                               "--look", "-650,-5200", "--dist", "17100", "--pitch", "76", "--yaw", "90"]
        app.launch()
        let map = app.otherElements["railroad"]
        XCTAssertTrue(map.waitForExistence(timeout: 120))
        XCTAssertEqual(map.frame.width, 1210, accuracy: 1, "Run on the 11-inch iPad Pro (M5)")
        func check(_ fragment: String, timeout: TimeInterval = 6) {
            let predicate = NSPredicate(format: "value CONTAINS %@", fragment)
            let reached = XCTNSPredicateExpectation(predicate: predicate, object: map)
            XCTAssertEqual(XCTWaiter.wait(for: [reached], timeout: timeout), .completed, "\(map.value ?? "")")
        }
        func tap(_ x: CGFloat, _ y: CGFloat = 67) {
            let origin = map.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0))
            origin.withOffset(CGVector(dx: x, dy: y)).tap()
        }
        func shot() {
            let attachment = XCTAttachment(screenshot: app.screenshot())
            attachment.lifetime = .keepAlways
            add(attachment)
        }
        shot()
        tap(46)
        check("paused")
        tap(46)
        check("playing")
        tap(-230)
        check("track,")
        tap(-14, 631)
        check("track on")
        tap(-40, 126)
        shot()
        check("1 tracks")
        tap(184)
        shot()
        check("2 tracks")
        tap(-184)
        check("look,")
        tap(-322)
        check("station,")
        tap(-40, 158)
        shot()
        check("1 stations")
        tap(92)
        shot()
        check("2 stations")
        tap(-92)
        check("look,")
        tap(-138)
        check("routing")
        shot()
        tap(-485, 760)
        check("1 trains")
        tap(138) // 2x
        check("delivered cargo", timeout: 90)
        shot()
        tap(230)
        check("saved")
        app.terminate()
        app.launchArguments = []
        app.launch()
        XCTAssertTrue(map.waitForExistence(timeout: 120))
        check("1 trains")
        check("delivered cargo")
    }
}
