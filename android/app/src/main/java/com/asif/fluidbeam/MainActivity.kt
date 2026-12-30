package com.asif.fluidbeam

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import uniffi.fluidbeam_core.FbEngine
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

class MainActivity : ComponentActivity() {
    private val ioExecutor = Executors.newCachedThreadPool()
    private lateinit var db: FluidBeamDb
    private var engine: FbEngine? = null
    private var engineInitError: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        db = FluidBeamDb(this)

        try {
            val idFile = File(filesDir, "identity.key").absolutePath
            engine = FbEngine(idFile, Build.MODEL ?: "Android", 53318u.toUShort())
        } catch (t: Throwable) {
            engineInitError = t.message ?: t.javaClass.simpleName
        }

        setContent {
            MaterialTheme {
                FluidBeamApp(
                    db = db,
                    engine = engine,
                    engineError = engineInitError,
                    onStageUris = { uris -> stageUrisToCache(uris) },
                    onStartTransferService = { label ->
                        val i = Intent(this, TransferForegroundService::class.java)
                            .putExtra(TransferForegroundService.EXTRA_LABEL, label)
                        startForegroundService(i)
                    },
                    onStopTransferService = {
                        val i = Intent(this, TransferForegroundService::class.java)
                            .setAction(TransferForegroundService.ACTION_STOP)
                        startService(i)
                    },
                    onRunBackground = { block -> ioExecutor.execute(block) },
                    onRunUi = { block -> runOnUiThread(block) },
                    receiveDir = (getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: filesDir).absolutePath,
                    consumePendingSharedText = { consumePendingPrefs() }
                )
            }
        }
    }

    private fun consumePendingPrefs(): String? {
        val prefs = getSharedPreferences("fluidbeam_prefs", MODE_PRIVATE)
        val shared = prefs.getString("pending_share_text", null)
            ?: prefs.getString("pending_clipboard_text", null)
        if (shared != null) {
            prefs.edit()
                .remove("pending_share_text")
                .remove("pending_clipboard_text")
                .apply()
        }
        return shared
    }

    private fun stageUrisToCache(uris: List<Uri>): List<String> {
        val stageDir = File(cacheDir, "outgoing").apply { mkdirs() }
        val paths = mutableListOf<String>()
        for (uri in uris) {
            val name = queryFileName(uri) ?: "file_${System.currentTimeMillis()}"
            val outFile = File(stageDir, name)
            contentResolver.openInputStream(uri)?.use { input ->
                outFile.outputStream().use { output -> input.copyTo(output) }
            }
            if (outFile.exists()) paths.add(outFile.absolutePath)
        }
        return paths
    }

    private fun queryFileName(uri: Uri): String? {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) return c.getString(0)
        }
        return null
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FluidBeamApp(
    db: FluidBeamDb,
    engine: FbEngine?,
    engineError: String?,
    onStageUris: (List<Uri>) -> List<String>,
    onStartTransferService: (String) -> Unit,
    onStopTransferService: () -> Unit,
    onRunBackground: (() -> Unit) -> Unit,
    onRunUi: (() -> Unit) -> Unit,
    receiveDir: String,
    consumePendingSharedText: () -> String?
) {
    var devices by remember { mutableStateOf(db.listDevices()) }
    var selected by remember { mutableStateOf(devices.first()) }
    var messages by remember { mutableStateOf(db.listMessages(selected.id)) }
    var draft by remember { mutableStateOf("") }
    var isReceiving by remember { mutableStateOf(false) }
    var showPairDialog by remember { mutableStateOf(false) }
    var pairName by remember { mutableStateOf("Asif's PC") }
    var pairAddr by remember { mutableStateOf(selected.addr) }
    var pairTicket by remember { mutableStateOf("") }
    var showBatteryGuide by remember { mutableStateOf(false) }

    fun refreshMessages() {
        messages = db.listMessages(selected.id)
    }

    LaunchedEffect(selected.id) {
        refreshMessages()
        consumePendingSharedText()?.let { pending ->
            db.addMessage(selected.id, true, pending, "queued")
            refreshMessages()
        }
    }

    val filePicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenMultipleDocuments()
    ) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        val eng = engine ?: return@rememberLauncherForActivityResult
        val target = selected
        val msg = db.addMessage(target.id, true, "Sending ${uris.size} file(s)...", "sending")
        refreshMessages()
        onStartTransferService("Sending ${uris.size} file(s) to ${target.name}")

        onRunBackground {
            try {
                val staged = onStageUris(uris)
                val res = eng.sendPaths(target.addr, staged)
                val summary = "Sent ${res.files} file(s) (${res.skipped} skipped) · ${"%.1f".format(res.mbPerSec)} MB/s"
                onRunUi {
                    db.updateMessageStatus(msg.id, "delivered")
                    db.addMessage(target.id, false, summary, "info")
                    refreshMessages()
                    onStopTransferService()
                }
            } catch (t: Throwable) {
                onRunUi {
                    db.updateMessageStatus(msg.id, "failed: ${t.message}")
                    refreshMessages()
                    onStopTransferService()
                }
            }
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(selected.name)
                        Text(
                            text = engine?.fingerprint()?.take(12)?.let { "ID: $it… · ${selected.addr}" }
                                ?: "Core error: $engineError",
                            style = MaterialTheme.typography.labelSmall
                        )
                    }
                },
                actions = {
                    TextButton(
                        enabled = !isReceiving && engine != null,
                        onClick = {
                            val eng = engine ?: return@TextButton
                            val target = selected
                            isReceiving = true
                            onStartTransferService("Listening on :53318")
                            val waitMsg = db.addMessage(target.id, false, "Listening on port 53318...", "receiving")
                            refreshMessages()
                            onRunBackground {
                                try {
                                    val res = eng.receiveOnce("0.0.0.0:53318", receiveDir)
                                    val summary = "Received ${res.files} file(s) · ${"%.1f".format(res.mbPerSec)} MB/s"
                                    onRunUi {
                                        db.updateMessageStatus(waitMsg.id, "delivered")
                                        db.addMessage(target.id, false, summary, "info")
                                        isReceiving = false
                                        refreshMessages()
                                        onStopTransferService()
                                    }
                                } catch (t: Throwable) {
                                    onRunUi {
                                        db.updateMessageStatus(waitMsg.id, "failed: ${t.message}")
                                        isReceiving = false
                                        refreshMessages()
                                        onStopTransferService()
                                    }
                                }
                            }
                        }
                    ) { Text(if (isReceiving) "Listening" else "Receive") }
                    TextButton(onClick = {
                        pairName = selected.name
                        pairAddr = selected.addr
                        pairTicket = ""
                        showPairDialog = true
                    }) { Text("Pair") }
                    TextButton(onClick = { showBatteryGuide = true }) { Text("Battery") }
                }
            )
        }
    ) { pad ->
        Column(Modifier.fillMaxSize().padding(pad).padding(12.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                devices.forEach { d ->
                    FilterChip(
                        selected = d.id == selected.id,
                        onClick = { selected = d },
                        label = { Text(d.name) }
                    )
                }
            }
            Spacer(Modifier.height(8.dp))
            LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                items(messages) { m ->
                    Surface(
                        tonalElevation = if (m.outgoing) 3.dp else 1.dp,
                        shape = MaterialTheme.shapes.medium
                    ) {
                        Column(Modifier.padding(10.dp)) {
                            Text(if (m.outgoing) "You: ${m.body}" else "${selected.name}: ${m.body}")
                            Text(m.status, style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { filePicker.launch(arrayOf("*/*")) }) {
                    Text("File")
                }
                OutlinedTextField(
                    value = draft,
                    onValueChange = { draft = it },
                    modifier = Modifier.weight(1f),
                    placeholder = { Text("Note or link...") }
                )
                Button(onClick = {
                    if (draft.isNotBlank()) {
                        db.addMessage(selected.id, true, draft.trim(), "saved")
                        draft = ""
                        refreshMessages()
                    }
                }) { Text("Send") }
            }
        }
    }

    if (showPairDialog) {
        AlertDialog(
            onDismissRequest = { showPairDialog = false },
            title = { Text("Pair / Set PC Address") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = pairName,
                        onValueChange = { pairName = it },
                        label = { Text("Device name") }
                    )
                    OutlinedTextField(
                        value = pairAddr,
                        onValueChange = { pairAddr = it },
                        label = { Text("IP:Port (e.g. 192.168.0.10:53318)") }
                    )
                    OutlinedTextField(
                        value = pairTicket,
                        onValueChange = { pairTicket = it },
                        label = { Text("Optional pairing ticket JSON") }
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    val finalName: String
                    val finalAddr: String
                    val finalFp: String
                    if (pairTicket.isNotBlank()) {
                        val json = runCatching { JSONObject(pairTicket.trim()) }.getOrNull()
                        finalName = json?.optString("device_name")?.ifBlank { null }
                            ?: json?.optString("deviceName")?.ifBlank { null }
                            ?: pairName.trim().ifEmpty { "Asif's PC" }
                        val host = json?.optString("host")?.ifBlank { null }
                            ?: json?.optString("ip")?.ifBlank { null }
                        val port = json?.optInt("port", 53318) ?: 53318
                        finalAddr = if (host != null) "$host:$port" else pairAddr.trim()
                        finalFp = json?.optString("fingerprint").orEmpty()
                    } else {
                        finalName = pairName.trim().ifEmpty { "Asif's PC" }
                        finalAddr = pairAddr.trim()
                        finalFp = ""
                    }
                    db.upsertDevice(finalName, finalAddr, "Owner", finalFp)
                    devices = db.listDevices()
                    selected = devices.firstOrNull { it.name == finalName } ?: devices.first()
                    showPairDialog = false
                }) { Text("Save") }
            }
        )
    }

    if (showBatteryGuide) {
        AlertDialog(
            onDismissRequest = { showBatteryGuide = false },
            title = { Text("OEM Battery Exemptions") },
            text = {
                Text(
                    "vivo Funtouch: iManager → App manager → Autostart + Battery → Unrestricted.\n" +
                        "POCO HyperOS/MIUI: App info → Battery saver → No restrictions.\n" +
                        "realme UI: App info → Battery usage → Allow background activity."
                )
            },
            confirmButton = {
                TextButton(onClick = { showBatteryGuide = false }) { Text("OK") }
            }
        )
    }
}
