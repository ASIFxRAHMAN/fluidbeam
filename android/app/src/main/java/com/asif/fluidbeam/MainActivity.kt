package com.asif.fluidbeam

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp

private data class ChatThread(val name: String, val trust: String, val preview: String, val online: Boolean)
private data class ChatMsg(val outgoing: Boolean, val text: String)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                FluidBeamPhase2Screen(
                    onStartTransferService = { label ->
                        val i = Intent(this, TransferForegroundService::class.java)
                            .putExtra(TransferForegroundService.EXTRA_LABEL, label)
                        startForegroundService(i)
                    }
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FluidBeamPhase2Screen(onStartTransferService: (String) -> Unit) {
    val devices = remember {
        listOf(
            ChatThread("Asif's PC", "Owner", "Ready · Auto-accept", true),
            ChatThread("Sister's POCO", "Family", "Accept prompt required", false),
            ChatThread("Father's realme 10", "Family", "Accept prompt required", false),
        )
    }
    var selected by remember { mutableStateOf(devices.first()) }
    var draft by remember { mutableStateOf("") }
    var pairingCode by remember { mutableStateOf("") }
    var showPairingDialog by remember { mutableStateOf(false) }
    var showBatteryGuide by remember { mutableStateOf(false) }
    val messages = remember {
        mutableStateListOf(
            ChatMsg(false, "FluidBeam Phase 2 ready on com.asif.fluidbeam"),
            ChatMsg(true, "Pair via QR or 6-char code + IP fallback")
        )
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("FluidBeam — ${selected.name}") },
                actions = {
                    TextButton(onClick = { showPairingDialog = true }) { Text("Pair") }
                    TextButton(onClick = { showBatteryGuide = true }) { Text("Battery") }
                }
            )
        }
    ) { pad ->
        Column(Modifier.fillMaxSize().padding(pad).padding(12.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                devices.forEach { d ->
                    FilterChip(
                        selected = d.name == selected.name,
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
                        Text(
                            text = if (m.outgoing) "You: ${m.text}" else "${selected.name}: ${m.text}",
                            modifier = Modifier.padding(10.dp)
                        )
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = draft,
                    onValueChange = { draft = it },
                    modifier = Modifier.weight(1f),
                    placeholder = { Text("Text or link...") }
                )
                Button(onClick = {
                    if (draft.isNotBlank()) {
                        messages.add(ChatMsg(true, draft.trim()))
                        onStartTransferService("Sending to ${selected.name}")
                        draft = ""
                    }
                }) { Text("Send") }
            }
        }
    }

    if (showPairingDialog) {
        AlertDialog(
            onDismissRequest = { showPairingDialog = false },
            title = { Text("Pair Device (QR / Code)") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Scan PC QR or enter 6-char code + IP fallback:")
                    OutlinedTextField(
                        value = pairingCode,
                        onValueChange = { pairingCode = it.uppercase() },
                        placeholder = { Text("e.g. 7K4M9P @ 192.168.0.10:53318") }
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    if (pairingCode.isNotBlank()) {
                        messages.add(ChatMsg(false, "Paired ticket queued: $pairingCode"))
                    }
                    showPairingDialog = false
                }) { Text("Pair") }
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
