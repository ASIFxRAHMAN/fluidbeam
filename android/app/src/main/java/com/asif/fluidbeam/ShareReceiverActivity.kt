package com.asif.fluidbeam

import android.content.Intent
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity

class ShareReceiverActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val sharedText = intent?.getStringExtra(Intent.EXTRA_TEXT)
        val prefs = getSharedPreferences("fluidbeam_prefs", MODE_PRIVATE)
        if (!sharedText.isNullOrBlank()) {
            prefs.edit().putString("pending_share_text", sharedText).apply()
            Toast.makeText(this, "Shared to FluidBeam", Toast.LENGTH_SHORT).show()
        } else {
            Toast.makeText(this, "Opened FluidBeam share target", Toast.LENGTH_SHORT).show()
        }
        startActivity(Intent(this, MainActivity::class.java))
        finish()
    }
}
