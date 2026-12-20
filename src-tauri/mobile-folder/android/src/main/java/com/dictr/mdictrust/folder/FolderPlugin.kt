package com.dictr.mdictrust.folder

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.view.inputmethod.InputMethodManager
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.lang.ref.WeakReference

@InvokeArg
class FolderArgs {
    lateinit var destination: String
}

@InvokeArg
class FocusArgs {
    lateinit var script: String
}

@InvokeArg
class SelectionArgs {
    var text: String = ""
}

@TauriPlugin
class FolderPlugin(private val activity: Activity) : Plugin(activity) {
    private var webView: WeakReference<WebView>? = null

    companion object {
        // As deep as the app looks for .mdx files in a folder (MAX_SCAN_DEPTH in library.rs).
        private const val MAX_SCAN_DEPTH = 6
        // Room left on the device after copying, for settings and the web view.
        private const val SPACE_MARGIN = 32L * 1024 * 1024

        @Volatile private var pendingWord: String? = null
        @Volatile private var current: WeakReference<FolderPlugin>? = null

        // Kept until the page has dictionaries to look it up in.
        fun lookUp(word: String) {
            pendingWord = word
            current?.get()?.offerWord()
        }
    }

    init {
        current = WeakReference(this)
    }

    private fun offerWord() {
        val word = pendingWord ?: return
        activity.runOnUiThread {
            val view = webView?.get() ?: return@runOnUiThread
            view.evaluateJavascript("window.mdictExternalLookup?.(${JSONObject.quote(word)}) === true") { handled ->
                if (handled == "true" && pendingWord == word) pendingWord = null
            }
        }
    }

    private var selectionMenu: SelectionMenu? = null

    @Command
    fun setSelection(invoke: Invoke) {
        val text = invoke.parseArgs(SelectionArgs::class.java).text
        activity.runOnUiThread { selectionMenu?.selectionChanged(text) }
        invoke.resolve()
    }

    @Command
    fun takeWord(invoke: Invoke) {
        val word = pendingWord
        pendingWord = null
        invoke.resolve(JSObject().apply { if (word != null) put("word", word) })
    }

    override fun load(webView: WebView) {
        this.webView = WeakReference(webView)
        selectionMenu = SelectionMenu.install(activity) { done ->
            val view = this.webView?.get()
            if (view == null) done()
            else view.evaluateJavascript("window.mdictLookupSelection?.() === true") { done() }
        }
        // The newest callback runs first, so register after Tauri has added its own.
        webView.post {
            (activity as? ComponentActivity)?.let {
                it.onBackPressedDispatcher.addCallback(it, backCallback)
            }
        }
    }

    // The page decides what Back means, such as closing Settings or returning to the previous word.
    private val backCallback = object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
            val view = webView?.get()
            if (view == null) {
                activity.moveTaskToBack(true)
                return
            }
            view.evaluateJavascript("window.mdictBack?.() === true") { handled ->
                if (handled != "true") activity.moveTaskToBack(true)
            }
        }
    }

    @Command
    fun focusLookup(invoke: Invoke) {
        val script = invoke.parseArgs(FocusArgs::class.java).script
        activity.runOnUiThread {
            val view = webView?.get()
            if (view == null) {
                invoke.reject("Search view is unavailable")
                return@runOnUiThread
            }
            view.requestFocus()
            view.evaluateJavascript(script) { focused ->
                if (focused == "true") {
                    view.post {
                        activity.getSystemService(InputMethodManager::class.java)
                            ?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
                    }
                }
                invoke.resolveObject(focused == "true")
            }
        }
    }

    @Command
    fun pickFolder(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        startActivityForResult(invoke, intent, "folderPicked")
    }

    @ActivityCallback
    fun folderPicked(invoke: Invoke, result: ActivityResult) {
        val tree = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || tree == null) {
            invoke.resolve(JSObject().apply { put("selected", false) })
            return
        }
        Thread {
            try {
                val destination = File(invoke.parseArgs(FolderArgs::class.java).destination)
                importDictionaries(tree, destination)
                invoke.resolve(JSObject().apply { put("selected", true) })
            } catch (error: Exception) {
                invoke.reject(error.message ?: "Could not copy the dictionary folder")
            }
        }.start()
    }

    private class Child(val id: String, val name: String, val isFolder: Boolean, val size: Long)
    private class FileCopy(val uri: Uri, val target: File, val size: Long)

    // Copies only what the app reads: each folder that holds an .mdx file, with everything in
    // it, since its resources may be in subfolders. Other files are left out, so choosing a
    // large folder such as Download does not copy all of it. The folders are listed first, so
    // a folder without dictionaries, or a full device, is reported before anything is copied.
    private fun importDictionaries(tree: Uri, destination: File) {
        val files = mutableListOf<FileCopy>()
        collect(tree, DocumentsContract.getTreeDocumentId(tree), destination, 0, false, files)
        if (files.isEmpty()) throw IOException("No .mdx files were found in the selected folder or its subfolders.")
        val needed = files.sumOf { it.size }
        val free = destination.usableSpace
        if (needed + SPACE_MARGIN > free) {
            throw IOException("Not enough free space: the dictionaries need ${megabytes(needed)} MB and ${megabytes(free)} MB is free.")
        }
        val resolver = activity.contentResolver
        for (file in files) {
            val parent = file.target.parentFile
            if (parent != null && !parent.isDirectory && !parent.mkdirs()) {
                throw IOException("Could not create folder: ${parent.name}")
            }
            val input = resolver.openInputStream(file.uri) ?: throw IOException("Could not read ${file.target.name}")
            input.use {
                if (!file.target.createNewFile()) throw IOException("Duplicate filename: ${file.target.name}")
                file.target.outputStream().use { output -> input.copyTo(output, 256 * 1024) }
            }
        }
    }

    // `copyAll` is set inside a folder that holds a dictionary. Elsewhere only folders are
    // searched, as deep as the app looks for dictionaries.
    private fun collect(tree: Uri, id: String, destination: File, depth: Int, copyAll: Boolean, files: MutableList<FileCopy>) {
        if (depth > 64) throw IOException("The dictionary folder has too many nested directories")
        val children = list(tree, id)
        val holdsDictionary = copyAll || children.any { !it.isFolder && it.name.endsWith(".mdx", ignoreCase = true) }
        for (child in children) {
            val target = File(destination, child.name)
            if (child.isFolder) {
                if (holdsDictionary || depth < MAX_SCAN_DEPTH) collect(tree, child.id, target, depth + 1, holdsDictionary, files)
            } else if (holdsDictionary) {
                files.add(FileCopy(DocumentsContract.buildDocumentUriUsingTree(tree, child.id), target, child.size))
            }
        }
    }

    private fun list(tree: Uri, id: String): List<Child> {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE)
        val listing = activity.contentResolver.query(children, columns, null, null, null)
            ?: throw IOException("Could not list the selected folder")
        // Close the provider cursor before listing subfolders.
        return listing.use { cursor ->
            buildList {
                while (cursor.moveToNext()) {
                    val name = cursor.getString(1)
                    if (name.isNullOrEmpty() || name == "." || name == ".." ||
                        name.any { it == '/' || it == '\\' || it.isISOControl() }) {
                        throw IOException("The selected folder contains an invalid filename")
                    }
                    val size = if (cursor.isNull(3)) 0L else cursor.getLong(3)
                    add(Child(cursor.getString(0), name, cursor.getString(2) == Document.MIME_TYPE_DIR, size))
                }
            }
        }
    }

    private fun megabytes(bytes: Long) = (bytes + 999_999) / 1_000_000
}
