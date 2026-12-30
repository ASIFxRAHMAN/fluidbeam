package com.asif.fluidbeam

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.ComponentActivity
import uniffi.fluidbeam_core.FbEngine
import java.io.File
import java.util.concurrent.Executors

class ShareReceiverActivity : ComponentActivity() {
    private val ioExecutor = Executors.newSingleThreadExecutor()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val action = intent?.action
        val mimeType = intent?.type.orEmpty()
        val sharedText = intent?.getStringExtra(Intent.EXTRA_TEXT)?.trim().orEmpty()
        val sharedUris = extractUris(intent)

        if (sharedUris.isEmpty() && sharedText.isEmpty()) {
            Toast.makeText(this, "Nothing to send", Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        val db = FluidBeamDb(this)
        val devices = db.listDevices()
        val target = devices.firstOrNull { it.trust.equals("Owner", ignoreCase = true) }
            ?: devices.firstOrNull()

        if (target == null) {
            Toast.makeText(this, "No paired device found", Toast.LENGTH_SHORT).show()
            finish()
            return
        }

        val label = when {
            sharedUris.isNotEmpty() -> "Sharing ${sharedUris.size} item(s) to ${target.name}..."
            else -> "Sending link/text to ${target.name}..."
        }
        Toast.makeText(this, label, Toast.LENGTH_SHORT).show()

        // Finish immediately so the user stays in Gallery/Chrome while it sends.
        val appContext = applicationContext
        val idFile = File(filesDir, "identity.key").absolutePath

        if (sharedUris.isNotEmpty()) {
            TransferForegroundService.start(appContext, "FluidBeam", label)
        }

        ioExecutor.execute {
            var engine: FbEngine? = null
            try {
                engine = FbEngine(idFile, Build.MODEL ?: "Android", 53318u.toUShort())
                if (sharedUris.isNotEmpty() && (action == Intent.ACTION_SEND || action == Intent.ACTION_SEND_MULTIPLE)) {
                    val msg = db.addMessage(target.id, true, "Shared ${sharedUris.size} item(s)", "sending")
                    val staged = stageUrisToCache(sharedUris)
                    if (staged.isEmpty()) {
                        db.updateMessageStatus(msg.id, "failed: could not read shared file")
                    } else {
                        val res = engine.sendPaths(target.addr, staged)
                        db.updateMessageStatus(msg.id, "delivered")
                        db.addMessage(
                            target.id,
                            false,
                            "Sent ${res.files} file(s) (${res.skipped} skipped) · ${"%.1f".format(res.mbPerSec)} MB/s",
                            "info"
                        )
                        showToast(appContext, "Sent ${res.files} item(s) to ${target.name}")
                    }
                } else if (sharedText.isNotEmpty() || mimeType.startsWith("text/")) {
                    val msg = db.addMessage(target.id, true, sharedText, "sending")
                    engine.sendText(target.addr, sharedText, false)
                    db.updateMessageStatus(msg.id, "delivered")
                    showToast(appContext, "Sent to ${target.name}")
                }
            } catch (t: Throwable) {
                if (sharedText.isNotEmpty() && sharedUris.isEmpty()) {
                    db.addMessage(target.id, true, sharedText, "pending (offline)")
                }
                showToast(appContext, "Send failed: ${t.message ?: "PC unreachable"}")
            } finally {
                if (sharedUris.isNotEmpty()) {
                    TransferForegroundService.stop(appContext)
                }
                runCatching { engine?.close() }
                ioExecutor.shutdown()
            }
        }

        finish()
    }

    @Suppress("DEPRECATION")
    private fun extractUris(intent: Intent?): List<Uri> {
        if (intent == null) return emptyList()
        return when (intent.action) {
            Intent.ACTION_SEND -> {
                val single = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM)
                }
                if (single != null) listOf(single) else emptyList()
            }
            Intent.ACTION_SEND_MULTIPLE -> {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
                        ?: emptyList()
                } else {
                    intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM) ?: emptyList()
                }
            }
            else -> emptyList()
        }
    }

    private fun stageUrisToCache(uris: List<Uri>): List<String> {
        val stageDir = File(cacheDir, "outgoing_share").apply {
            deleteRecursively()
            mkdirs()
        }
        val paths = mutableListOf<String>()
        for (uri in uris) {
            val name = sanitizeName(queryFileName(uri) ?: "shared_${System.currentTimeMillis()}")
            val outFile = File(stageDir, name)
            runCatching {
                contentResolver.openInputStream(uri)?.use { input ->
                    outFile.outputStream().use { output -> input.copyTo(output) }
                }
            }
            if (outFile.exists() && outFile.length() > 0L) {
                paths.add(outFile.absolutePath)
            }
        }
        return paths
    }

    private fun sanitizeName(name: String): String {
        val cleaned = name.replace("/", "_").replace("\\", "_").trim()
        return if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") "item" else cleaned
    }

    private fun queryFileName(uri: Uri): String? {
        return runCatching {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull()
    }

    private fun showToast(context: android.content.Context, text: String) {
        android.os.Handler(android.os.Looper.getMainLooper()).post {
            Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
        }
    }
}
