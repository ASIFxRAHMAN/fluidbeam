package com.asif.fluidbeam

import android.content.ClipboardManager
import android.content.Context
import android.service.quicksettings.TileService
import android.widget.Toast

class ClipboardTileService : TileService() {
    override fun onClick() {
        super.onClick()
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val text = cm.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
        if (text.isBlank()) {
            Toast.makeText(this, "Clipboard is empty", Toast.LENGTH_SHORT).show()
            return
        }
        // Phase 2 hook: queue `text` into FluidBeam SQLite outbox for Owner PC.
        getSharedPreferences("fluidbeam_prefs", Context.MODE_PRIVATE)
            .edit()
            .putString("pending_clipboard_text", text)
            .apply()
        Toast.makeText(this, "Queued clipboard for PC", Toast.LENGTH_SHORT).show()
    }
}
