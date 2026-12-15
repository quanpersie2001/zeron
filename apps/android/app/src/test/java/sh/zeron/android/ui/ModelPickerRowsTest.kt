package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ModelPickerRowsTest {
    private val rows = listOf(
        ModelPickerRow("visible", "Visible", "Here"),
        ModelPickerRow("other", "Other", null),
    )

    @Test
    fun theCurrentModelStaysInTheListWhenPreferencesHideIt() {
        val out = keepingCurrentModel(rows, "codex", "codex" to "hidden") { "Label $it" }
        assertEquals(listOf("hidden", "visible", "other"), out.map { it.id })
        assertEquals("Label hidden", out.first().label)
    }

    @Test
    fun currentRowsAreNotDuplicatedOrAddedToAnotherProvider() {
        val current = rows + ModelPickerRow("hidden", "Hidden", null)
        assertEquals(current, keepingCurrentModel(current, "codex", "codex" to "hidden") { it })
        assertEquals(rows, keepingCurrentModel(rows, "codex", "claude-code" to "hidden") { it })
        assertEquals(rows, keepingCurrentModel(rows, "codex", "codex" to null) { it })
    }
}
