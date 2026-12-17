package com.dictr.mdictrust.folder

import android.app.Activity
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.Window

// Starts the text selection menu with Look up, Copy and Select all, followed by the
// usual system items such as Share and other apps' actions.
// Menus for editable text, such as the search box, are left as they are.
class SelectionMenu private constructor(
    private val activity: Activity,
    private val original: Window.Callback,
    private val lookUp: () -> Unit,
) : Window.Callback by original {

    companion object {
        private const val LOOK_UP = 0x4d444c55
        private const val COPY = 0x4d444c56
        private const val SELECT_ALL = 0x4d444c57

        fun install(activity: Activity, lookUp: () -> Unit) {
            val window = activity.window ?: return
            val callback = window.callback ?: return
            if (callback !is SelectionMenu) window.callback = SelectionMenu(activity, callback, lookUp)
        }
    }

    override fun onActionModeStarted(mode: ActionMode?) {
        original.onActionModeStarted(mode)
        if (mode?.type == ActionMode.TYPE_FLOATING) runCatching { arrange(mode) }
    }

    private fun arrange(mode: ActionMode) {
        val menu = mode.menu
        if (menu.findItem(LOOK_UP) != null) return
        val items = (0 until menu.size()).map { menu.getItem(it) }
        val name = { item: MenuItem ->
            runCatching { activity.resources.getResourceEntryName(item.itemId) }.getOrDefault("")
        }
        val editable = items.any {
            it.itemId == android.R.id.paste || it.itemId == android.R.id.cut ||
                name(it).contains("paste") || name(it).endsWith("cut")
        }
        if (editable) return

        // "Look up with MDict-RT" from this app would repeat "Look up".
        for (item in items) {
            if (item.intent?.component?.packageName == activity.packageName) item.isVisible = false
        }
        menu.add(Menu.NONE, LOOK_UP, 0, "Look up").apply {
            setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
            setOnMenuItemClickListener {
                lookUp()
                mode.finish()
                true
            }
        }
        // Copy and Select all move up next to Look up. The originals stay in the menu,
        // hidden, and still do the work, so the web view handles them as usual.
        val copy = items.firstOrNull { it.itemId == android.R.id.copy || name(it).endsWith("_copy") }
        val selectAll = items.firstOrNull {
            it.itemId == android.R.id.selectAll || name(it).endsWith("select_all")
        }
        for ((id, item) in listOf(COPY to copy, SELECT_ALL to selectAll)) {
            if (item == null || !item.isVisible) continue
            val originalId = item.itemId
            item.isVisible = false
            menu.add(Menu.NONE, id, 0, item.title).apply {
                icon = item.icon
                setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
                setOnMenuItemClickListener { menu.performIdentifierAction(originalId, 0) }
            }
        }
        // Redraws the toolbar from the changed menu without rebuilding the menu.
        mode.invalidateContentRect()
    }
}
