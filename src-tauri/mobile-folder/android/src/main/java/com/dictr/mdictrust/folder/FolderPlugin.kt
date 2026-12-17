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
                copyDirectory(tree, DocumentsContract.getTreeDocumentId(tree), destination, 0)
                invoke.resolve(JSObject().apply { put("selected", true) })
            } catch (error: Exception) {
                invoke.reject(error.message ?: "Could not copy the dictionary folder")
            }
        }.start()
    }

    private fun copyDirectory(tree: Uri, id: String, destination: File, depth: Int) {
        if (depth > 64) throw IOException("The dictionary folder has too many nested directories")
        val resolver = activity.contentResolver
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE)
        val listing = resolver.query(children, columns, null, null, null)
            ?: throw IOException("Could not list the selected folder")
        // Close the provider cursor before recursing or copying large archives.
        val entries = listing.use { cursor ->
            buildList {
                while (cursor.moveToNext()) {
                    add(Triple(cursor.getString(0), cursor.getString(1), cursor.getString(2)))
                }
            }
        }
        for ((childId, name, mime) in entries) {
            if (name.isNullOrEmpty() || name == "." || name == ".." ||
                name.any { it == '/' || it == '\\' || it.isISOControl() }) {
                throw IOException("The selected folder contains an invalid filename")
            }
            val target = File(destination, name)
            if (mime == Document.MIME_TYPE_DIR) {
                if (!target.mkdir()) throw IOException("Could not create folder: $name")
                copyDirectory(tree, childId, target, depth + 1)
            } else {
                val uri = DocumentsContract.buildDocumentUriUsingTree(tree, childId)
                val input = resolver.openInputStream(uri) ?: throw IOException("Could not read $name")
                input.use {
                    if (!target.createNewFile()) throw IOException("Duplicate filename: $name")
                    target.outputStream().use { output -> input.copyTo(output, 256 * 1024) }
                }
            }
        }
    }
}
