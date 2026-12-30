package com.asif.fluidbeam

import android.app.PendingIntent
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.widget.Toast
import uniffi.fluidbeam_core.FbEngine
import java.io.File
import java.util.concurrent.Executors

class ClipboardTileService : TileService() {
    private val ioExecutor = Executors.newSingleThreadExecutor()

    override fun onStartListening() {
        super.onStartListening()
        qsTile?.let { tile ->
            tile.label = "Send to PC"
            tile.state = Tile.STATE_INACTIVE
            tile.updateTile()
        }
    }

    override fun onClick() {
        super.onClick()

        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val clipText = runCatching {
            cm.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString()?.trim().orEmpty()
        }.getOrDefault("")

        if (clipText.isEmpty()) {
            // Android 10+ often blocks reading clipboard without window focus;
            // open FluidBeam so the user can tap Send/Paste in the composer.
            val launch = Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                val pi = PendingIntent.getActivity(
                    this,
                    0,
                    launch,
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
                )
                startActivityAndCollapse(pi)
            } else {
                @Suppress("DEPRECATION")
                startActivityAndCollapse(launch)
            }
            return
        }

        val db = FluidBeamDb(this)
        val devices = db.listDevices()
        val target = devices.firstOrNull { it.trust.equals("Owner", ignoreCase = true) }
            ?: devices.firstOrNull()

        if (target == null) {
            showToast("No paired device found")
            return
        }

        qsTile?.let { tile ->
            tile.state = Tile.STATE_ACTIVE
            tile.updateTile()
        }

        val appContext = applicationContext
        val idFile = File(filesDir, "identity.key").absolutePath

        ioExecutor.execute {
            var engine: FbEngine? = null
            try {
                engine = FbEngine(idFile, Build.MODEL ?: "Android", 53318u.toUShort())
                val msg = db.addMessage(target.id, true, clipText, "sending")
                engine.sendText(target.addr, clipText, true)
                db.updateMessageStatus(msg.id, "delivered")
                showToast("Clipboard sent to ${target.name}")
            } catch (t: Throwable) {
                db.addMessage(target.id, true, clipText, "pending (offline)")
                showToast("Saved offline: ${t.message ?: "PC unreachable"}")
            } finally {
                runCatching { engine?.close() }
                Handler(Looper.getMainLooper()).post {
                    qsTile?.let { tile ->
                        tile.state = Tile.STATE_INACTIVE
                        tile.updateTile()
                    }
                }
            }
        }
    }

    override fun onDestroy() {
        ioExecutor.shutdown()
        super.onDestroy()
    }

    private fun showToast(text: String) {
        Handler(Looper.getMainLooper()).post {
            Toast.makeText(applicationContext, text, Toast.LENGTH_SHORT).show()
        }
    }
}
