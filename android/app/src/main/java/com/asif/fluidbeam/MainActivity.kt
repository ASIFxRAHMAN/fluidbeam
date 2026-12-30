package com.asif.fluidbeam

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.ui.graphics.asImageBitmap
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.BarcodeEncoder
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import uniffi.fluidbeam_core.parsePairingTicket
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.DocumentsContract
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import uniffi.fluidbeam_core.FbEngine
import uniffi.fluidbeam_core.FbProgressListener
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

private data class ActiveTransferUi(
    val msgId: Long,
    val direction: String, // "Sending" or "Receiving"
    val file: String,
    val doneBytes: Long,
    val totalBytes: Long,
    val speedMbps: Double,
    val etaSeconds: Long?
)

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
                    onStageTree = { treeUri -> stageTreeToCache(treeUri) },
                    onStartTransferService = { title, text ->
                        TransferForegroundService.start(this, title, text)
                    },
                    onUpdateTransferService = { title, text, progress ->
                        TransferForegroundService.updateProgress(this, title, text, progress, 100)
                    },
                    onStopTransferService = {
                        TransferForegroundService.stop(this)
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
        val stageDir = File(cacheDir, "outgoing").apply {
            deleteRecursively()
            mkdirs()
        }
        val paths = mutableListOf<String>()
        for (uri in uris) {
            val name = sanitizeName(queryFileName(uri) ?: "file_${System.currentTimeMillis()}")
            val outFile = File(stageDir, name)
            contentResolver.openInputStream(uri)?.use { input ->
                outFile.outputStream().use { output -> input.copyTo(output) }
            }
            if (outFile.exists()) paths.add(outFile.absolutePath)
        }
        return paths
    }

    private fun stageTreeToCache(treeUri: Uri): List<String> {
        val stageDir = File(cacheDir, "outgoing_folder").apply {
            deleteRecursively()
            mkdirs()
        }
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val rootDocUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
        val rootName = sanitizeName(queryFileName(rootDocUri) ?: "folder_${System.currentTimeMillis()}")
        val rootFolder = File(stageDir, rootName).apply { mkdirs() }
        copyTreeRecursive(treeUri, rootDocId, rootFolder)
        return listOf(rootFolder.absolutePath)
    }

    private fun copyTreeRecursive(treeUri: Uri, parentDocId: String, destDir: File) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE
        )
        contentResolver.query(childrenUri, projection, null, null, null)?.use { c ->
            while (c.moveToNext()) {
                val childDocId = c.getString(0) ?: continue
                val rawName = c.getString(1) ?: "item"
                val mimeType = c.getString(2).orEmpty()
                val safeName = sanitizeName(rawName)
                if (mimeType == DocumentsContract.Document.MIME_TYPE_DIR) {
                    val subDir = File(destDir, safeName).apply { mkdirs() }
                    copyTreeRecursive(treeUri, childDocId, subDir)
                } else {
                    val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, childDocId)
                    val outFile = File(destDir, safeName)
                    contentResolver.openInputStream(docUri)?.use { input ->
                        outFile.outputStream().use { output -> input.copyTo(output) }
                    }
                }
            }
        }
    }

    private fun sanitizeName(name: String): String {
        val cleaned = name.replace("/", "_").replace("\\", "_").trim()
        return if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") "item" else cleaned
    }

    private fun queryFileName(uri: Uri): String? {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) return c.getString(0)
        }
        return null
    }
}

private fun formatEta(seconds: Long?): String {
    if (seconds == null || seconds <= 0L) return ""
    return if (seconds >= 60L) {
        val m = seconds / 60L
        val s = seconds % 60L
        " · ${m}m ${s}s left"
    } else {
        " · ${seconds}s left"
    }
}

private fun generateQrBitmap(content: String, sizePx: Int = 512): Bitmap? {
    return runCatching {
        BarcodeEncoder().encodeBitmap(content, BarcodeFormat.QR_CODE, sizePx, sizePx)
    }.getOrNull()
}

private fun randomPairingCode(): String {
    val chars = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
    return (1..6).map { chars.random() }.joinToString("")
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FluidBeamApp(
    db: FluidBeamDb,
    engine: FbEngine?,
    engineError: String?,
    onStageUris: (List<Uri>) -> List<String>,
    onStageTree: (Uri) -> List<String>,
    onStartTransferService: (String, String) -> Unit,
    onUpdateTransferService: (String, String, Int) -> Unit,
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
    var isSending by remember { mutableStateOf(false) }
    var activeTransfer by remember { mutableStateOf<ActiveTransferUi?>(null) }
    val keepListening = remember { AtomicBoolean(false) }

    var showPairDialog by remember { mutableStateOf(false) }
    var pairName by remember { mutableStateOf("Asif's PC") }
    var pairAddr by remember { mutableStateOf(selected.addr) }
    var pairTicket by remember { mutableStateOf("") }
    var showBatteryGuide by remember { mutableStateOf(false) }

    var pairCode by remember { mutableStateOf("") }
    var showMyQr by remember { mutableStateOf(false) }
    var myQrBitmap by remember { mutableStateOf<Bitmap?>(null) }
    var myQrCode by remember { mutableStateOf("") }
    var pairError by remember { mutableStateOf<String?>(null) }

    val qrScanner = rememberLauncherForActivityResult(ScanContract()) { result ->
        val raw = result.contents ?: return@rememberLauncherForActivityResult
        pairTicket = raw
        val parsed = runCatching { parsePairingTicket(raw) }.getOrNull()
        if (parsed != null) {
            pairName = parsed.deviceName
            pairAddr = "${parsed.host}:${parsed.port}"
            pairCode = parsed.code
            pairError = null
        } else {
            pairError = "Scanned QR is not a valid FluidBeam ticket"
        }
    }

    fun refreshMessages() {
        messages = db.listMessages(selected.id)
    }

    fun makeProgressListener(
        msgId: Long,
        direction: String,
        peerName: String,
        startedAtMs: Long
    ): FbProgressListener = object : FbProgressListener {
        override fun onProgress(file: String, doneBytes: ULong, totalBytes: ULong) {
            val done = doneBytes.toLong()
            val total = totalBytes.toLong()
            val elapsedSec = ((System.currentTimeMillis() - startedAtMs).coerceAtLeast(1L)) / 1000.0
            val speedMbps = (done / 1_000_000.0) / elapsedSec
            val etaSec = if (done > 0L && total > done && speedMbps > 0.01) {
                ((total - done) / 1_000_000.0 / speedMbps).toLong()
            } else {
                null
            }
            val pct = if (total > 0L) ((done * 100L) / total).toInt().coerceIn(0, 100) else -1
            val shortFile = file.substringAfterLast('/')
            val statusText = buildString {
                if (pct >= 0) append("$pct% · ")
                append("%.1f MB/s".format(speedMbps))
                append(formatEta(etaSec))
            }
            onRunUi {
                activeTransfer = ActiveTransferUi(
                    msgId = msgId,
                    direction = direction,
                    file = shortFile,
                    doneBytes = done,
                    totalBytes = total,
                    speedMbps = speedMbps,
                    etaSeconds = etaSec
                )
                onUpdateTransferService("$direction $shortFile", statusText, pct)
            }
        }
    }

    fun sendStaged(label: String, stageBlock: () -> List<String>) {
        val eng = engine ?: return
        val target = selected
        val msg = db.addMessage(target.id, true, label, "sending")
        isSending = true
        refreshMessages()
        onStartTransferService("Sending to ${target.name}", label)

        val startedAtMs = System.currentTimeMillis()
        val listener = makeProgressListener(msg.id, "Sending", target.name, startedAtMs)

        onRunBackground {
            try {
                val staged = stageBlock()
                val res = eng.sendPathsWithProgress(target.addr, staged, listener)
                val summary = "Sent ${res.files} file(s) (${res.skipped} skipped) · ${"%.1f".format(res.mbPerSec)} MB/s"
                onRunUi {
                    db.updateMessageStatus(msg.id, "delivered")
                    db.addMessage(target.id, false, summary, "info")
                    activeTransfer = null
                    isSending = false
                    refreshMessages()
                    if (!isReceiving) onStopTransferService()
                }
            } catch (t: Throwable) {
                val errText = t.message ?: "error"
                val status = if (errText.contains("cancelled", ignoreCase = true)) {
                    "cancelled"
                } else {
                    "failed: $errText"
                }
                onRunUi {
                    db.updateMessageStatus(msg.id, status)
                    activeTransfer = null
                    isSending = false
                    refreshMessages()
                    if (!isReceiving) onStopTransferService()
                }
            }
        }
    }

    fun startReceiveLoop() {
        val eng = engine ?: return
        if (isReceiving) return
        val target = selected
        keepListening.set(true)
        isReceiving = true
        onStartTransferService("FluidBeam", "Listening on :53318")

        onRunBackground {
            while (keepListening.get()) {
                val waitId = arrayOf(0L)
                val doneLatch = java.util.concurrent.CountDownLatch(1)
                onRunUi {
                    val m = db.addMessage(target.id, false, "Listening on port 53318...", "receiving")
                    waitId[0] = m.id
                    refreshMessages()
                    doneLatch.countDown()
                }
                doneLatch.await()

                val startedAtMs = System.currentTimeMillis()
                val listener = makeProgressListener(waitId[0], "Receiving", target.name, startedAtMs)
                try {
                    val event = eng.receiveOnceEvent("0.0.0.0:53318", receiveDir, listener)
                    onRunUi {
                        activeTransfer = null
                        if (event.kind == "text") {
                            val tag = if (event.isClipboard) "clipboard" else "received"
                            db.updateMessageStatus(waitId[0], "delivered")
                            db.addMessage(target.id, false, event.text, tag)
                        } else {
                            val summary = "Received ${event.files} file(s) · ${"%.1f".format(event.mbPerSec)} MB/s"
                            db.updateMessageStatus(waitId[0], "delivered")
                            db.addMessage(target.id, false, summary, "info")
                        }
                        refreshMessages()
                    }
                } catch (t: Throwable) {
                    val errText = t.message ?: "error"
                    val wasStopped = !keepListening.get() || errText.contains("cancelled", ignoreCase = true)
                    onRunUi {
                        activeTransfer = null
                        db.updateMessageStatus(
                            waitId[0],
                            if (wasStopped) "cancelled" else "failed: $errText"
                        )
                        refreshMessages()
                    }
                    if (wasStopped) break
                }
            }
            onRunUi {
                isReceiving = false
                activeTransfer = null
                if (!isSending) onStopTransferService()
            }
        }
    }

    fun stopReceiveLoop() {
        keepListening.set(false)
        engine?.cancelActive()
    }

    DisposableEffect(engine) {
        TransferForegroundService.onCancelRequested = {
            keepListening.set(false)
            engine?.cancelActive()
        }
        onDispose {
            TransferForegroundService.onCancelRequested = null
        }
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
        sendStaged("Sending ${uris.size} file(s)...") { onStageUris(uris) }
    }

    val folderPicker = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocumentTree()
    ) { treeUri ->
        if (treeUri == null) return@rememberLauncherForActivityResult
        sendStaged("Sending folder...") { onStageTree(treeUri) }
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
                        enabled = engine != null,
                        onClick = {
                            if (isReceiving) stopReceiveLoop() else startReceiveLoop()
                        }
                    ) { Text(if (isReceiving) "Stop" else "Receive") }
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
                items(messages, key = { it.id }) { m ->
                    val progress = activeTransfer?.takeIf { it.msgId == m.id }
                    Surface(
                        tonalElevation = if (m.outgoing) 3.dp else 1.dp,
                        shape = MaterialTheme.shapes.medium,
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Column(Modifier.padding(10.dp)) {
                            Text(if (m.outgoing) "You: ${m.body}" else "${selected.name}: ${m.body}")
                            if (progress != null && progress.totalBytes > 0L) {
                                val fraction = (progress.doneBytes.toFloat() / progress.totalBytes.toFloat()).coerceIn(0f, 1f)
                                val pct = (fraction * 100f).toInt()
                                Spacer(Modifier.height(6.dp))
                                LinearProgressIndicator(
                                    progress = { fraction },
                                    modifier = Modifier.fillMaxWidth()
                                )
                                Row(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Text(
                                        text = "${progress.file} · $pct% · ${"%.1f".format(progress.speedMbps)} MB/s${formatEta(progress.etaSeconds)}",
                                        style = MaterialTheme.typography.labelSmall,
                                        modifier = Modifier.weight(1f)
                                    )
                                    TextButton(onClick = { engine?.cancelActive() }) {
                                        Text("Cancel")
                                    }
                                }
                            } else {
                                Text(m.status, style = MaterialTheme.typography.labelSmall)
                            }
                        }
                    }
                }
            }
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedButton(
                    enabled = !isSending && engine != null,
                    contentPadding = PaddingValues(horizontal = 10.dp),
                    onClick = { filePicker.launch(arrayOf("*/*")) }
                ) { Text("File") }
                OutlinedButton(
                    enabled = !isSending && engine != null,
                    contentPadding = PaddingValues(horizontal = 10.dp),
                    onClick = { folderPicker.launch(null) }
                ) { Text("Folder") }
                OutlinedTextField(
                    value = draft,
                    onValueChange = { draft = it },
                    modifier = Modifier.weight(1f),
                    placeholder = { Text("Note or link...") },
                    singleLine = true
                )
                Button(
                    enabled = draft.isNotBlank(),
                    contentPadding = PaddingValues(horizontal = 12.dp),
                    onClick = {
                        val text = draft.trim()
                        draft = ""
                        val target = selected
                        val msg = db.addMessage(target.id, true, text, "sending")
                        refreshMessages()
                        val eng = engine
                        if (eng == null) {
                            db.updateMessageStatus(msg.id, "pending (no core)")
                            refreshMessages()
                            return@Button
                        }
                        onRunBackground {
                            try {
                                eng.sendText(target.addr, text, false)
                                onRunUi {
                                    db.updateMessageStatus(msg.id, "delivered")
                                    refreshMessages()
                                }
                            } catch (t: Throwable) {
                                onRunUi {
                                    db.updateMessageStatus(msg.id, "pending (offline)")
                                    refreshMessages()
                                }
                            }
                        }
                    }
                ) { Text("Send") }
            }
        }
    }

    if (showPairDialog) {
        AlertDialog(
            onDismissRequest = { showPairDialog = false },
            title = { Text("Pair / Verify Device") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(
                            onClick = {
                                val opts = ScanOptions().apply {
                                    setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                                    setPrompt("Scan FluidBeam pairing QR")
                                    setBeepEnabled(false)
                                    setOrientationLocked(false)
                                }
                                qrScanner.launch(opts)
                            }
                        ) { Text("Scan QR") }
                        OutlinedButton(
                            enabled = engine != null,
                            onClick = {
                                val eng = engine ?: return@OutlinedButton
                                val code = randomPairingCode()
                                val host = pairAddr.substringBefore(':').ifBlank { "0.0.0.0" }
                                val port = pairAddr.substringAfter(':', "53318")
                                    .toUShortOrNull() ?: 53318u.toUShort()
                                val ticket = runCatching {
                                    eng.makePairingTicket(Build.MODEL ?: "Android", host, port, code)
                                }.getOrNull()
                                if (ticket != null) {
                                    myQrCode = ticket.code
                                    myQrBitmap = generateQrBitmap(ticket.rawJson)
                                    showMyQr = true
                                } else {
                                    pairError = "Could not generate pairing QR"
                                }
                            }
                        ) { Text("My QR") }
                    }
                    OutlinedTextField(
                        value = pairName,
                        onValueChange = { pairName = it },
                        label = { Text("Device name") },
                        singleLine = true
                    )
                    OutlinedTextField(
                        value = pairAddr,
                        onValueChange = { pairAddr = it },
                        label = { Text("IP:Port (e.g. 192.168.0.10:53318)") },
                        singleLine = true
                    )
                    OutlinedTextField(
                        value = pairCode,
                        onValueChange = { pairCode = it.uppercase().take(6) },
                        label = { Text("6-char code (optional)") },
                        singleLine = true
                    )
                    OutlinedTextField(
                        value = pairTicket,
                        onValueChange = { pairTicket = it },
                        label = { Text("Or paste ticket JSON") }
                    )
                    pairError?.let { err ->
                        Text(
                            text = err,
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.labelSmall
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    val finalName: String
                    val finalAddr: String
                    val finalFp: String
                    if (pairTicket.isNotBlank()) {
                        val parsed = runCatching { parsePairingTicket(pairTicket.trim()) }.getOrNull()
                        if (parsed != null) {
                            if (pairCode.isNotBlank() && !pairCode.equals(parsed.code, ignoreCase = true)) {
                                pairError = "6-char code does not match ticket (${parsed.code})"
                                return@TextButton
                            }
                            finalName = parsed.deviceName.ifBlank { pairName.trim().ifEmpty { "Asif's PC" } }
                            finalAddr = "${parsed.host}:${parsed.port}"
                            finalFp = parsed.fingerprint
                        } else {
                            val json = runCatching { JSONObject(pairTicket.trim()) }.getOrNull()
                            finalName = json?.optString("device_name")?.ifBlank { null }
                                ?: json?.optString("deviceName")?.ifBlank { null }
                                ?: pairName.trim().ifEmpty { "Asif's PC" }
                            val host = json?.optString("host")?.ifBlank { null }
                                ?: json?.optString("ip")?.ifBlank { null }
                            val port = json?.optInt("port", 53318) ?: 53318
                            finalAddr = if (host != null) "$host:$port" else pairAddr.trim()
                            finalFp = json?.optString("fingerprint").orEmpty()
                        }
                    } else {
                        finalName = pairName.trim().ifEmpty { "Asif's PC" }
                        finalAddr = pairAddr.trim()
                        finalFp = ""
                    }
                    db.upsertDevice(finalName, finalAddr, "Owner", finalFp)
                    devices = db.listDevices()
                    selected = devices.firstOrNull { it.name == finalName } ?: devices.first()
                    pairError = null
                    showPairDialog = false
                }) { Text("Save") }
            }
        )
    }

    if (showMyQr) {
        AlertDialog(
            onDismissRequest = { showMyQr = false },
            title = { Text("My Pairing QR") },
            text = {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    myQrBitmap?.let { bmp ->
                        Image(
                            bitmap = bmp.asImageBitmap(),
                            contentDescription = "FluidBeam Pairing QR",
                            modifier = Modifier.size(220.dp)
                        )
                    }
                    Text(
                        text = "Code: $myQrCode",
                        style = MaterialTheme.typography.titleMedium
                    )
                    engine?.fingerprint()?.take(16)?.let { fp ->
                        Text(
                            text = "Fingerprint: $fp…",
                            style = MaterialTheme.typography.labelSmall
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { showMyQr = false }) { Text("Done") }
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
