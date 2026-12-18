package com.dictr.mdictrust.folder

import android.app.Activity
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.Window

// When one word is selected, the text selection menu starts with Look up, Copy and
// Select all, followed by the usual system items such as Share and other apps' actions.
// Longer selections, and menus for editable text such as the search box, keep the
// system menu as it is.
//
// The three items are copies of the web view's own items, with the same group, id and
// intent, so the web view handles them as usual: "Look up" is its "Look up with MDict-RT"
// item, which passes the selected text to LookupActivity.
class SelectionMenu private constructor(
    private val activity: Activity,
    private val original: Window.Callback,
    private val lookUp: (done: () -> Unit) -> Unit,
) : Window.Callback by original {

    companion object {
        private const val LOOK_UP = 0x4d444c55

        fun install(activity: Activity, lookUp: (done: () -> Unit) -> Unit): SelectionMenu? {
            val window = activity.window ?: return null
            val callback = window.callback ?: return null
            if (callback is SelectionMenu) return callback
            return SelectionMenu(activity, callback, lookUp).also { window.callback = it }
        }

        fun isWord(text: String) = text.isNotBlank() && text.trim().none { it.isWhitespace() }
    }

    // The newest selection in the page, as the page reports it.
    private var selection = ""
    private var mode: ActionMode? = null
    // Items hidden and added for the current menu, so a longer selection can restore it.
    private val hidden = mutableListOf<MenuItem>()
    private val added = mutableListOf<MenuItem>()

    fun selectionChanged(text: String) {
        selection = text
        update()
        // The web view may rebuild its menu just after the selection changes, which drops
        // the items added here, so the menu is checked again shortly afterwards.
        activity.window?.decorView?.postDelayed({ update() }, 150)
    }

    private fun update() {
        val current = mode ?: return
        runCatching {
            if (!isWord(selection)) {
                restore(current)
            } else if (added.isEmpty() || rebuilt(current.menu)) {
                hidden.clear()
                added.clear()
                arrange(current)
            }
        }
    }

    // True when the menu no longer holds the items added to it.
    private fun rebuilt(menu: Menu): Boolean {
        val items = (0 until menu.size()).map { menu.getItem(it) }
        return added.any { item -> items.none { it === item } }
    }

    override fun onActionModeStarted(mode: ActionMode?) {
        original.onActionModeStarted(mode)
        if (mode?.type != ActionMode.TYPE_FLOATING) return
        this.mode = mode
        hidden.clear()
        added.clear()
        if (isWord(selection)) runCatching { arrange(mode) }
    }

    override fun onActionModeFinished(mode: ActionMode?) {
        if (mode === this.mode) {
            this.mode = null
            hidden.clear()
            added.clear()
        }
        original.onActionModeFinished(mode)
    }

    private fun arrange(mode: ActionMode) {
        val menu = mode.menu
        val items = (0 until menu.size()).map { menu.getItem(it) }
        val names = items.associateWith {
            runCatching { activity.resources.getResourceEntryName(it.itemId) }.getOrDefault("")
        }
        val name = { item: MenuItem -> names[item] ?: "" }
        val editable = items.any {
            it.itemId == android.R.id.paste || it.itemId == android.R.id.cut ||
                name(it).contains("paste") || name(it).endsWith("cut")
        }
        if (editable) return

        val ownLookUp = items.firstOrNull { it.intent?.component?.packageName == activity.packageName }
        val copy = items.firstOrNull { it.itemId == android.R.id.copy || name(it).endsWith("_copy") }
        val selectAll = items.firstOrNull {
            it.itemId == android.R.id.selectAll || name(it).endsWith("select_all")
        }

        if (ownLookUp != null) {
            moveToFront(menu, ownLookUp, "Look up")
        } else {
            // Without the web view's own item, look up the selection from the page instead.
            added += menu.add(Menu.NONE, LOOK_UP, 0, "Look up").apply {
                setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
                setOnMenuItemClickListener {
                    lookUp { mode.finish() }
                    true
                }
            }
        }
        if (copy?.isVisible == true) moveToFront(menu, copy, copy.title)
        if (selectAll?.isVisible == true) moveToFront(menu, selectAll, selectAll.title)
        // Redraws the toolbar from the changed menu without rebuilding the menu.
        mode.invalidateContentRect()
    }

    private fun restore(mode: ActionMode) {
        if (added.isEmpty() && hidden.isEmpty()) return
        // The copies are hidden rather than removed: they share ids with the originals.
        for (item in added) item.isVisible = false
        for (item in hidden) item.isVisible = true
        hidden.clear()
        added.clear()
        mode.invalidateContentRect()
    }

    // Menu items cannot be reordered, so the item is hidden and an identical copy is
    // added after the ones already moved to the front.
    private fun moveToFront(menu: Menu, item: MenuItem, title: CharSequence?) {
        item.isVisible = false
        hidden += item
        added += menu.add(item.groupId, item.itemId, 0, title ?: "").apply {
            intent = item.intent
            icon = item.icon
            setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        }
    }
}
