import XCTest
@testable import Zeron

final class ModelPickerRowsTests: XCTestCase {
    private let rows = [
        ModelPickerRow(id: "visible", label: "Visible", detail: "Here"),
        ModelPickerRow(id: "other", label: "Other", detail: nil),
    ]

    func testTheCurrentModelStaysInTheListWhenPreferencesHideIt() {
        let out = keepingCurrentModel(rows, harness: "codex", current: (harness: "codex", model: "hidden")) { "Label \($0)" }
        XCTAssertEqual(out.map(\.id), ["hidden", "visible", "other"])
        XCTAssertEqual(out.first?.label, "Label hidden")
    }

    func testCurrentRowsAreNotDuplicatedOrAddedToAnotherProvider() {
        let current = rows + [ModelPickerRow(id: "hidden", label: "Hidden", detail: nil)]
        XCTAssertEqual(keepingCurrentModel(current, harness: "codex", current: (harness: "codex", model: "hidden")) { $0 }, current)
        XCTAssertEqual(keepingCurrentModel(rows, harness: "codex", current: (harness: "claude-code", model: "hidden")) { $0 }, rows)
        XCTAssertEqual(keepingCurrentModel(rows, harness: "codex", current: (harness: "codex", model: nil)) { $0 }, rows)
    }
}
