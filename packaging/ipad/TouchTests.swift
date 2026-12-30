import XCTest

final class TouchTests: XCTestCase {
    func testMapDragAndPinch() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launchEnvironment["SMR_TEST_CAMERA"] = "1"
        app.launchArguments = ["--scenario", "US_East", "--ai", "0", "--city", "Dover",
                               "--look", "-650,-5200", "--dist", "17100", "--yaw", "90"]
        app.launch()
        let map = app.otherElements["railroad"]
        XCTAssertTrue(map.waitForExistence(timeout: 120))
        func view() throws -> [Double] {
            let text = try XCTUnwrap(map.value as? String)
            let values = text.components(separatedBy: "camera ").last!.split(separator: " ").compactMap { Double($0) }
            XCTAssertEqual(values.count, 6, text)
            return values
        }
        let initial = try view()
        let start = map.coordinate(withNormalizedOffset: CGVector(dx: 0.4, dy: 0.5))
        start.press(forDuration: 0.1, thenDragTo: start.withOffset(CGVector(dx: 150, dy: 0)))
        let moved = try view()
        XCTAssertNotEqual(initial[0], moved[0])
        XCTAssertEqual(initial[3...], moved[3...])
        map.pinch(withScale: 1.6, velocity: 1)
        let zoomed = try view()
        XCTAssertLessThan(zoomed[3], moved[3])
        XCTAssertEqual(zoomed[4...], moved[4...])
    }

    func testSwitchFromOpenGLToMetal() throws {
        continueAfterFailure = false
        let app = XCUIApplication()
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launchEnvironment["SMR_TEST_CAMERA"] = "1"
        app.launchArguments = ["--scenario", "US_East", "--ai", "0", "--city", "Dover",
                               "--driver", "opengl", "--options", "--options-tab", "2", "--options-list", "10"]
        app.launch()
        let map = app.otherElements["railroad"]
        XCTAssertTrue(map.waitForExistence(timeout: 120))
        let initial = try XCTUnwrap(map.value as? String)
        XCTAssertTrue(initial.contains("OpenGL ES 3"), initial)
        let center = map.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        // Native Metal is always the first driver, including builds without ANGLE.
        center.withOffset(CGVector(dx: -200, dy: -76)).tap()
        center.withOffset(CGVector(dx: -90, dy: 273)).tap()
        let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "value CONTAINS 'Native Metal'"), object: map)
        XCTAssertEqual(XCTWaiter.wait(for: [ready], timeout: 120), .completed)
        let resumed = try XCTUnwrap(map.value as? String)
        XCTAssertEqual(initial.components(separatedBy: "camera ").last, resumed.components(separatedBy: "camera ").last)
    }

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
