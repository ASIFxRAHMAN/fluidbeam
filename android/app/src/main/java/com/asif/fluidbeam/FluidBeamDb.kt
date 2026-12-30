package com.asif.fluidbeam

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper

data class DeviceRecord(
    val id: Long,
    val name: String,
    val addr: String,
    val trust: String,
    val fingerprint: String
)

data class MessageRecord(
    val id: Long,
    val deviceId: Long,
    val outgoing: Boolean,
    val body: String,
    val status: String,
    val createdAt: Long
)

class FluidBeamDb(context: Context) : SQLiteOpenHelper(context, "fluidbeam.db", null, 1) {

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE devices (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                addr TEXT NOT NULL,
                trust TEXT NOT NULL,
                fingerprint TEXT NOT NULL DEFAULT ''
            )
            """.trimIndent()
        )
        db.execSQL(
            """
            CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id INTEGER NOT NULL,
                outgoing INTEGER NOT NULL,
                body TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL
            )
            """.trimIndent()
        )
        // Seed default Owner PC entry (update IP via Pair button)
        db.insert("devices", null, ContentValues().apply {
            put("name", "Asif's PC")
            put("addr", "192.168.0.10:53318")
            put("trust", "Owner")
            put("fingerprint", "")
        })
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    fun listDevices(): List<DeviceRecord> {
        val out = mutableListOf<DeviceRecord>()
        readableDatabase.rawQuery(
            "SELECT id, name, addr, trust, fingerprint FROM devices ORDER BY id ASC",
            null
        ).use { c ->
            while (c.moveToNext()) {
                out.add(
                    DeviceRecord(
                        id = c.getLong(0),
                        name = c.getString(1),
                        addr = c.getString(2),
                        trust = c.getString(3),
                        fingerprint = c.getString(4)
                    )
                )
            }
        }
        return out
    }

    fun upsertDevice(name: String, addr: String, trust: String, fingerprint: String = ""): Long {
        val existing = listDevices().firstOrNull { it.name.equals(name, ignoreCase = true) }
        val cv = ContentValues().apply {
            put("name", name)
            put("addr", addr)
            put("trust", trust)
            put("fingerprint", fingerprint)
        }
        return if (existing != null) {
            writableDatabase.update("devices", cv, "id = ?", arrayOf(existing.id.toString()))
            existing.id
        } else {
            writableDatabase.insert("devices", null, cv)
        }
    }

    fun listMessages(deviceId: Long): List<MessageRecord> {
        val out = mutableListOf<MessageRecord>()
        readableDatabase.rawQuery(
            "SELECT id, device_id, outgoing, body, status, created_at FROM messages WHERE device_id = ? ORDER BY id ASC",
            arrayOf(deviceId.toString())
        ).use { c ->
            while (c.moveToNext()) {
                out.add(
                    MessageRecord(
                        id = c.getLong(0),
                        deviceId = c.getLong(1),
                        outgoing = c.getInt(2) == 1,
                        body = c.getString(3),
                        status = c.getString(4),
                        createdAt = c.getLong(5)
                    )
                )
            }
        }
        return out
    }

    fun addMessage(deviceId: Long, outgoing: Boolean, body: String, status: String): MessageRecord {
        val now = System.currentTimeMillis()
        val id = writableDatabase.insert("messages", null, ContentValues().apply {
            put("device_id", deviceId)
            put("outgoing", if (outgoing) 1 else 0)
            put("body", body)
            put("status", status)
            put("created_at", now)
        })
        return MessageRecord(id, deviceId, outgoing, body, status, now)
    }

    fun updateMessageStatus(messageId: Long, status: String) {
        writableDatabase.update(
            "messages",
            ContentValues().apply { put("status", status) },
            "id = ?",
            arrayOf(messageId.toString())
        )
    }
}
