package com.dictr.mdictrust.folder

import android.app.Activity
import android.content.Intent
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.Window

// Turns the text selection menu in definitions into Look up, Copy and Select all.
// Menus for editable text, such as the search box, are left as they are.
class SelectionMenu private constructor(
    private val activity: Activity,
    private val original: Window.Callback,
    private val lookUp: () -> Unit,
) : Window.Callback by original {

    companion object {
        private const val LOOK_UP = 0x4d444c55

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
        val items = (0 until menu.size()).map { menu.getItem(it) }
        val names = items.associateWith { item ->
            runCatching { activity.resources.getResourceEntryName(item.itemId) }.getOrDefault("")
        }
        val isCopy = { item: MenuItem -> item.itemId == android.R.id.copy || names[item]!!.endsWith("copy") }
        val isSelectAll = { item: MenuItem ->
            item.itemId == android.R.id.selectAll || names[item]!!.endsWith("select_all")
        }
        val editable = items.any {
            it.itemId == android.R.id.paste || it.itemId == android.R.id.cut ||
                names[it]!!.contains("paste") || names[it]!!.endsWith("cut")
        }
        if (editable) return

        // Without a recognised Copy item, only remove the apps' text actions, which "Look up" replaces.
        val known = items.any(isCopy)
        for (item in items) {
            val textAction = item.intent?.action == Intent.ACTION_PROCESS_TEXT
            // Hidden rather than removed: several text actions can share one item id.
            if (textAction || (known && !isCopy(item) && !isSelectAll(item))) item.isVisible = false
        }
        if (menu.findItem(LOOK_UP) == null) {
            menu.add(Menu.NONE, LOOK_UP, 0, "Look up").apply {
                setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
                setOnMenuItemClickListener {
                    lookUp()
                    mode.finish()
                    true
                }
            }
        }
        // Redraws the toolbar from the changed menu without rebuilding the menu.
        mode.invalidateContentRect()
    }
}
