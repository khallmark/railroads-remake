import XCTest

final class TouchTests: XCTestCase {
    func testBuildRouteAndSave() {
        continueAfterFailure = false
        let app = XCUIApplication()
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launchEnvironment["SMR_IPAD_TEST"] = "1"
        app.launchArguments = ["--scenario", "US_East", "--ai", "0", "--city", "Dover",
                               "--look", "-1000,-4150", "--dist", "10200", "--pitch", "76", "--yaw", "90"]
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
        tap(-64, 595)
        check("track on")
        tap(-4, 150)
        shot()
        check("1 tracks")
        tap(184)
        shot()
        check("2 tracks")
        tap(-184)
        check("look,")
        tap(-322)
        check("station,")
        tap(-12, 193)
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
