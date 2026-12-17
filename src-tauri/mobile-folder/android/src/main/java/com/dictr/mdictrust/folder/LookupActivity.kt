package com.dictr.mdictrust.folder

import android.app.Activity
import android.content.Intent
import android.os.Bundle

// Receives text from "Look up with MDict-RT" in a text selection menu or the Share menu
// and passes it to the main window.
class LookupActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val text = intent?.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)
            ?: intent?.getCharSequenceExtra(Intent.EXTRA_TEXT)
        // Shared text can be a whole passage; look up its first line.
        val word = text?.toString()?.trim()?.lineSequence()?.first()?.trim()?.take(200)
        if (!word.isNullOrEmpty()) FolderPlugin.lookUp(word)
        packageManager.getLaunchIntentForPackage(packageName)?.let {
            it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            startActivity(it)
        }
        finish()
    }
}
