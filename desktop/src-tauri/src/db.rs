use rusqlite::{params, Connection, Result};
use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize)]
pub struct DeviceRecord {
    pub id: i64,
    pub name: String,
    pub addr: String,
    pub trust: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageRecord {
    pub id: i64,
    pub device_id: i64,
    pub outgoing: bool,
    pub body: String,
    pub status: String,
    pub created_at: i64,
}

pub struct Db {
    conn: Mutex<Connection>,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().expect("db lock poisoned");
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS devices (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                addr TEXT NOT NULL,
                trust TEXT NOT NULL,
                fingerprint TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                device_id INTEGER NOT NULL,
                outgoing INTEGER NOT NULL,
                body TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            ",
        )?;

        let count: i64 = conn.query_row("SELECT COUNT(*) FROM devices", [], |r| r.get(0))?;
        if count == 0 {
            conn.execute(
                "INSERT INTO devices (name, addr, trust, fingerprint) VALUES (?1, ?2, ?3, ?4)",
                params!["vivo V23e", "192.168.0.20:53318", "Owner", ""],
            )?;
        }
        Ok(())
    }

    pub fn list_devices(&self) -> Result<Vec<DeviceRecord>> {
        let conn = self.conn.lock().expect("db lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, name, addr, trust, fingerprint FROM devices ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DeviceRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                addr: r.get(2)?,
                trust: r.get(3)?,
                fingerprint: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    pub fn upsert_device(
        &self,
        name: &str,
        addr: &str,
        trust: &str,
        fingerprint: &str,
    ) -> Result<i64> {
        let conn = self.conn.lock().expect("db lock poisoned");
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM devices WHERE LOWER(name) = LOWER(?1) LIMIT 1",
                params![name],
                |r| r.get(0),
            )
            .ok();

        if let Some(id) = existing {
            conn.execute(
                "UPDATE devices SET name = ?1, addr = ?2, trust = ?3, fingerprint = ?4 WHERE id = ?5",
                params![name, addr, trust, fingerprint, id],
            )?;
            Ok(id)
        } else {
            conn.execute(
                "INSERT INTO devices (name, addr, trust, fingerprint) VALUES (?1, ?2, ?3, ?4)",
                params![name, addr, trust, fingerprint],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }

    pub fn list_messages(&self, device_id: i64) -> Result<Vec<MessageRecord>> {
        let conn = self.conn.lock().expect("db lock poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, device_id, outgoing, body, status, created_at
             FROM messages WHERE device_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![device_id], |r| {
            let outgoing_int: i64 = r.get(2)?;
            Ok(MessageRecord {
                id: r.get(0)?,
                device_id: r.get(1)?,
                outgoing: outgoing_int == 1,
                body: r.get(3)?,
                status: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_message(
        &self,
        device_id: i64,
        outgoing: bool,
        body: &str,
        status: &str,
    ) -> Result<MessageRecord> {
        let now = now_millis();
        let conn = self.conn.lock().expect("db lock poisoned");
        conn.execute(
            "INSERT INTO messages (device_id, outgoing, body, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![device_id, if outgoing { 1 } else { 0 }, body, status, now],
        )?;
        let id = conn.last_insert_rowid();
        Ok(MessageRecord {
            id,
            device_id,
            outgoing,
            body: body.to_string(),
            status: status.to_string(),
            created_at: now,
        })
    }

    #[allow(dead_code)]
    pub fn update_message_status(&self, message_id: i64, status: &str) -> Result<()> {
        let conn = self.conn.lock().expect("db lock poisoned");
        conn.execute(
            "UPDATE messages SET status = ?1 WHERE id = ?2",
            params![status, message_id],
        )?;
        Ok(())
    }
}
