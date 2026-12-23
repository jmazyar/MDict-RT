package com.dictr.mdictrust.folder

import android.app.Activity
import android.view.ActionMode
import android.view.Choreographer
import android.view.Menu
import android.view.MenuItem
import android.view.Window

// When one word is selected, the text selection menu starts with Look up, Copy and
// Select all, followed by the usual system items such as Share and other apps' actions.
// Longer selections, and menus for editable text such as the search box, keep the
// system menu as it is, without this app's own "MDict-RT" item.
//
// The three items are copies of the web view's own items, with the same group, id and
// intent, so the web view handles them as usual: "Look up" is its "MDict-RT"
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
    // Copies hidden by an earlier arrangement of this menu, used again instead of adding more.
    private val spare = mutableListOf<MenuItem>()
    // The menu items and selection last handled, so unchanged frames are skipped quickly.
    private var seen: List<MenuItem> = emptyList()
    private var seenWord: Boolean? = null

    fun selectionChanged(text: String) {
        selection = text
        update()
    }

    // The web view rebuilds its menu whenever it likes, such as when the selection moves or
    // other apps' items arrive, and that drops the changes made here. While the menu is open,
    // it is checked once per frame and arranged again when needed.
    private val frameCheck = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (mode == null) return
            update()
            Choreographer.getInstance().postFrameCallback(this)
        }
    }

    override fun onActionModeStarted(mode: ActionMode?) {
        original.onActionModeStarted(mode)
        if (mode?.type != ActionMode.TYPE_FLOATING) return
        val watching = this.mode != null
        this.mode = mode
        forget()
        update()
        if (!watching) Choreographer.getInstance().postFrameCallback(frameCheck)
    }

    override fun onActionModeFinished(mode: ActionMode?) {
        if (mode === this.mode) {
            this.mode = null
            forget()
            Choreographer.getInstance().removeFrameCallback(frameCheck)
        }
        original.onActionModeFinished(mode)
    }

    private fun forget() {
        hidden.clear()
        added.clear()
        spare.clear()
        seen = emptyList()
        seenWord = null
    }

    private fun update() {
        val current = mode ?: return
        runCatching {
            val items = items(current.menu)
            val word = isWord(selection)
            if (word == seenWord && items.size == seen.size && items.indices.all { items[it] === seen[it] }) {
                return@runCatching
            }
            // A rebuilt menu no longer holds the items added to it.
            if ((added + spare).any { item -> items.none { it === item } }) {
                hidden.clear()
                added.clear()
                spare.clear()
            }
            if (word && !editable(items)) {
                if (added.isEmpty()) arrange(current, items)
            } else {
                restore(current)
                hideOwnItem(current, items)
            }
            seen = items(current.menu)
            seenWord = word
        }
    }

    private fun items(menu: Menu) = (0 until menu.size()).map { menu.getItem(it) }

    private fun name(item: MenuItem) =
        runCatching { activity.resources.getResourceEntryName(item.itemId) }.getOrDefault("")

    // Menus for editable text, such as the search box, have Paste or Cut.
    private fun editable(items: List<MenuItem>) = items.any {
        it.itemId == android.R.id.paste || it.itemId == android.R.id.cut ||
            name(it).let { name -> name.contains("paste") || name.endsWith("cut") }
    }

    private fun isOwnItem(item: MenuItem) = item.intent?.component?.packageName == activity.packageName

    private fun hideOwnItem(mode: ActionMode, items: List<MenuItem>) {
        val own = items.filter { it.isVisible && isOwnItem(it) && it !in added }
        if (own.isEmpty()) return
        own.forEach { it.isVisible = false }
        mode.invalidateContentRect()
    }

    private fun arrange(mode: ActionMode, items: List<MenuItem>) {
        val menu = mode.menu
        // Copies hidden by an earlier arrangement are not candidates; visible items come first.
        val visibleFirst = items.filter { it !in spare }.sortedByDescending { it.isVisible }
        val ownLookUp = visibleFirst.firstOrNull { isOwnItem(it) }
        val copy = visibleFirst.firstOrNull { it.itemId == android.R.id.copy || name(it).endsWith("_copy") }
        val selectAll = visibleFirst.firstOrNull {
            it.itemId == android.R.id.selectAll || name(it).endsWith("select_all")
        }

        if (ownLookUp != null) {
            moveToFront(menu, ownLookUp, "Look up")
        } else {
            // Without the web view's own item, look up the selection from the page instead.
            added += (reuse(Menu.NONE, LOOK_UP) ?: menu.add(Menu.NONE, LOOK_UP, 0, "Look up")).apply {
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
        spare += added
        for (item in hidden) if (!isOwnItem(item)) item.isVisible = true
        hidden.clear()
        added.clear()
        mode.invalidateContentRect()
    }

    private fun reuse(groupId: Int, itemId: Int): MenuItem? =
        spare.firstOrNull { it.groupId == groupId && it.itemId == itemId }?.also {
            spare.remove(it)
            it.isVisible = true
        }

    // Menu items cannot be reordered, so the item is hidden and an identical copy is
    // added after the ones already moved to the front.
    private fun moveToFront(menu: Menu, item: MenuItem, title: CharSequence?) {
        item.isVisible = false
        hidden += item
        added += (reuse(item.groupId, item.itemId) ?: menu.add(item.groupId, item.itemId, 0, title ?: "")).apply {
            this.title = title ?: ""
            intent = item.intent
            icon = item.icon
            setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        }
    }
}
