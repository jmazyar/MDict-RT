package com.dictr.mdictrust.folder

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.system.Os
import android.system.OsConstants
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
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.lang.ref.WeakReference
import java.util.concurrent.Executors

@InvokeArg
class LinkArgs {
    lateinit var link: String
}

@InvokeArg
class OpenArgs {
    lateinit var link: String
    lateinit var id: String
}

@InvokeArg
class CopyArgs {
    lateinit var link: String
    lateinit var destination: String
}

@InvokeArg
class KeepArgs {
    var keep: String? = null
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
        // A folder's address stops working when it is moved or renamed, or its storage removed.
        private const val FOLDER_GONE = "the folder was moved, renamed or removed, or the app may no longer read it."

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

    // The dictionaries are read where they are. The app keeps access to the chosen folder, so it
    // can list it again at the next start and find new dictionaries.
    @Command
    fun pickFolder(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        startActivityForResult(invoke, intent, "folderPicked")
    }

    @ActivityCallback
    fun folderPicked(invoke: Invoke, result: ActivityResult) {
        val tree = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || tree == null) {
            invoke.resolve(JSObject().apply { put("selected", false) })
            return
        }
        val persistent = try {
            activity.contentResolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            true
        } catch (error: SecurityException) {
            false
        }
        invoke.resolve(JSObject().apply {
            put("selected", true)
            put("link", tree.toString())
            put("persistent", persistent)
        })
    }

    // Folders are listed, files opened and copied away from the main thread.
    private val work = Executors.newCachedThreadPool()

    private fun inBackground(invoke: Invoke, failure: String, task: () -> Unit) {
        work.execute {
            try {
                task()
            } catch (error: Exception) {
                invoke.reject(error.message ?: failure)
            }
        }
    }

    // The files of each folder that holds a dictionary, as the app reads them.
    @Command
    fun listFolder(invoke: Invoke) {
        val args = invoke.parseArgs(LinkArgs::class.java)
        inBackground(invoke, "Could not read the dictionary folder") {
            val tree = Uri.parse(args.link)
            val listed = try {
                listDictionaries(tree)
            } catch (error: SecurityException) {
                throw IOException(FOLDER_GONE)
            } catch (error: FileNotFoundException) {
                throw IOException(FOLDER_GONE)
            } catch (error: IllegalArgumentException) {
                throw IOException(FOLDER_GONE)
            }
            val files = JSArray()
            for (file in listed) {
                files.put(JSObject().apply {
                    put("path", file.path)
                    put("id", file.id)
                    put("size", file.size)
                    put("modified", file.modified)
                })
            }
            invoke.resolve(JSObject().apply {
                put("name", folderName(tree))
                put("files", files)
            })
        }
    }

    // Opens a listed file and hands its descriptor to the app, which closes it. A file the
    // app cannot read at any position, such as one streamed from cloud storage, gives -1.
    @Command
    fun openFile(invoke: Invoke) {
        val args = invoke.parseArgs(OpenArgs::class.java)
        inBackground(invoke, "Could not open the file") {
            val uri = DocumentsContract.buildDocumentUriUsingTree(Uri.parse(args.link), args.id)
            val file = activity.contentResolver.openFileDescriptor(uri, "r")
                ?: throw IOException("Could not open the file")
            val regular = try {
                OsConstants.S_ISREG(Os.fstat(file.fileDescriptor).st_mode)
            } catch (error: Exception) {
                false
            }
            if (!regular) {
                file.close()
                invoke.resolve(JSObject().apply { put("fd", -1) })
            } else {
                invoke.resolve(JSObject().apply { put("fd", file.detachFd()) })
            }
        }
    }

    // For a folder that cannot be read where it is, when the user agreed to a copy.
    @Command
    fun copyFolder(invoke: Invoke) {
        val args = invoke.parseArgs(CopyArgs::class.java)
        inBackground(invoke, "Could not copy the dictionary folder") {
            importDictionaries(Uri.parse(args.link), File(args.destination))
            invoke.resolve(JSObject().apply { put("selected", true) })
        }
    }

    // Android keeps only a limited number of folder permissions for each app.
    @Command
    fun releaseFolders(invoke: Invoke) {
        val keep = invoke.parseArgs(KeepArgs::class.java).keep
        val resolver = activity.contentResolver
        for (permission in resolver.persistedUriPermissions) {
            if (permission.uri.toString() == keep) continue
            try {
                resolver.releasePersistableUriPermission(permission.uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } catch (error: SecurityException) {
            }
        }
        invoke.resolve()
    }

    private fun folderName(tree: Uri): String {
        val uri = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        return try {
            activity.contentResolver.query(uri, arrayOf(Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            } ?: ""
        } catch (error: Exception) {
            ""
        }
    }

    private class Child(val id: String, val name: String, val isFolder: Boolean, val size: Long, val modified: Long)
    private class Listed(val path: String, val id: String, val size: Long, val modified: Long)

    // Only what the app reads: each folder that holds an .mdx file, with everything in it,
    // since its resources may be in subfolders. Other files are left out, so choosing a large
    // folder such as Download does not list all of it.
    private fun listDictionaries(tree: Uri): List<Listed> {
        val files = mutableListOf<Listed>()
        collect(tree, DocumentsContract.getTreeDocumentId(tree), "", 0, false, files)
        if (files.isEmpty()) throw IOException("No .mdx files were found in the selected folder or its subfolders.")
        return files
    }

    // The folders are listed first, so a full device is reported before anything is copied.
    private fun importDictionaries(tree: Uri, destination: File) {
        val files = listDictionaries(tree)
        val needed = files.sumOf { it.size }
        val free = destination.usableSpace
        if (needed + SPACE_MARGIN > free) {
            throw IOException("Not enough free space: the dictionaries need ${megabytes(needed)} MB and ${megabytes(free)} MB is free.")
        }
        val resolver = activity.contentResolver
        for (file in files) {
            val target = File(destination, file.path)
            val parent = target.parentFile
            if (parent != null && !parent.isDirectory && !parent.mkdirs()) {
                throw IOException("Could not create folder: ${parent.name}")
            }
            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, file.id)
            val input = resolver.openInputStream(uri) ?: throw IOException("Could not read ${target.name}")
            input.use {
                if (!target.createNewFile()) throw IOException("Duplicate filename: ${target.name}")
                target.outputStream().use { output -> input.copyTo(output, 256 * 1024) }
            }
        }
    }

    // `copyAll` is set inside a folder that holds a dictionary. Elsewhere only folders are
    // searched, as deep as the app looks for dictionaries.
    private fun collect(tree: Uri, id: String, prefix: String, depth: Int, copyAll: Boolean, files: MutableList<Listed>) {
        if (depth > 64) throw IOException("The dictionary folder has too many nested directories")
        val children = list(tree, id)
        val holdsDictionary = copyAll || children.any { !it.isFolder && it.name.endsWith(".mdx", ignoreCase = true) }
        for (child in children) {
            val path = if (prefix.isEmpty()) child.name else "$prefix/${child.name}"
            if (child.isFolder) {
                if (holdsDictionary || depth < MAX_SCAN_DEPTH) collect(tree, child.id, path, depth + 1, holdsDictionary, files)
            } else if (holdsDictionary) {
                files.add(Listed(path, child.id, child.size, child.modified))
            }
        }
    }

    private fun list(tree: Uri, id: String): List<Child> {
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED)
        val listing = activity.contentResolver.query(children, columns, null, null, null)
            ?: throw IOException("Could not list the selected folder")
        // Close the provider cursor before listing subfolders.
        return listing.use { cursor ->
            buildList {
                while (cursor.moveToNext()) {
                    val name = cursor.getString(1)
                    if (name.isNullOrEmpty() || name == "." || name == ".." ||
                        name.any { it == '/' || it == '\\' || it.isISOControl() }) {
                        // Not a name the app can use: left out, like a file it does not read.
                        continue
                    }
                    val size = if (cursor.isNull(3)) 0L else cursor.getLong(3)
                    val modified = if (cursor.isNull(4)) 0L else cursor.getLong(4)
                    add(Child(cursor.getString(0), name, cursor.getString(2) == Document.MIME_TYPE_DIR, size, modified))
                }
            }
        }
    }

    private fun megabytes(bytes: Long) = (bytes + 999_999) / 1_000_000
}
