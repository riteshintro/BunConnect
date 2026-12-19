//! Chat history: one SQLite file in the data folder (`chats.db`). The core is the only writer, so
//! every window (main, notch, the phone's UI) reads the same history. Rows are only ever added,
//! never rewritten, so a long history stays cheap.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

static DB: OnceLock<Mutex<Connection>> = OnceLock::new();

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Msg {
    /// The row's id, once kept (to delete it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub me: bool,
    #[serde(default)]
    pub text: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

pub fn open(dir: &Path) -> rusqlite::Result<()> {
    let db = Connection::open(dir.join("chats.db"))?;
    db.execute_batch(
        "PRAGMA journal_mode = WAL;
         CREATE TABLE IF NOT EXISTS msgs (
             id INTEGER PRIMARY KEY,
             peer TEXT NOT NULL,
             me INTEGER NOT NULL,
             text TEXT NOT NULL,
             files TEXT,
             path TEXT,
             at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS msgs_peer ON msgs (peer, id);",
    )?;
    let _ = DB.set(Mutex::new(db));
    Ok(())
}

fn with<T>(f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T, String> {
    let db = DB.get().ok_or("Chat history isn't open")?;
    let mut db = db.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut db).map_err(|e| e.to_string())
}

fn insert(db: &Connection, peer: &str, m: &Msg) -> rusqlite::Result<usize> {
    let files = m.files.as_ref().filter(|f| !f.is_empty()).map(|f| serde_json::to_string(f).unwrap_or_default());
    db.execute(
        "INSERT INTO msgs (peer, me, text, files, path, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![peer, m.me, m.text, files, m.path, m.at],
    )
}

/// Keep a message; gives its id.
pub fn add(peer: &str, m: &Msg) -> Result<i64, String> {
    with(|db| insert(db, peer, m).map(|_| db.last_insert_rowid()))
}

pub fn delete(id: i64) -> Result<(), String> {
    with(|db| db.execute("DELETE FROM msgs WHERE id = ?1", [id])).map(|_| ())
}

/// Now, in milliseconds (what the UI's `Date.now()` gives).
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The latest `limit` messages with each device, oldest first.
pub fn recent(limit: u32) -> Result<HashMap<String, Vec<Msg>>, String> {
    with(|db| {
        let mut q = db.prepare(
            "SELECT peer, me, text, files, path, at, id FROM (
                 SELECT *, row_number() OVER (PARTITION BY peer ORDER BY id DESC) AS n FROM msgs
             ) WHERE n <= ?1 ORDER BY id",
        )?;
        let mut all: HashMap<String, Vec<Msg>> = HashMap::new();
        let rows = q.query_map([limit], |r| {
            let files: Option<String> = r.get(3)?;
            Ok((
                r.get::<_, String>(0)?,
                Msg { id: r.get(6)?, me: r.get(1)?, text: r.get(2)?, files: files.and_then(|f| serde_json::from_str(&f).ok()), path: r.get(4)?, at: r.get(5)? },
            ))
        })?;
        for row in rows {
            let (peer, m) = row?;
            all.entry(peer).or_default().push(m);
        }
        Ok(all)
    })
}

pub fn clear(peer: &str) -> Result<(), String> {
    with(|db| db.execute("DELETE FROM msgs WHERE peer = ?1", [peer])).map(|_| ())
}

/// One time: the history the UI kept in its own storage before this file existed.
pub fn import(all: HashMap<String, Vec<Msg>>) -> Result<(), String> {
    with(|db| {
        let tx = db.transaction()?;
        for (peer, msgs) in &all {
            for m in msgs {
                insert(&tx, peer, m)?;
            }
        }
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_recent_clear() {
        let dir = std::env::temp_dir().join(format!("bunc-chat-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        open(&dir).unwrap();
        let m = |me, text: &str, at| Msg { id: None, me, text: text.into(), at, files: None, path: None };
        import(HashMap::from([("a".into(), vec![m(false, "old", 1)])])).unwrap();
        for i in 0..5 {
            add("a", &m(true, &format!("a{i}"), 10 + i)).unwrap();
        }
        add("b", &Msg { files: Some(vec!["x.pdf".into()]), ..m(false, "", 20) }).unwrap();
        let r = recent(3).unwrap();
        assert_eq!(r["a"].iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["a2", "a3", "a4"]);
        assert_eq!(r["b"][0].files.as_deref(), Some(&["x.pdf".to_string()][..]));
        let gone = r["a"][0].id.unwrap();
        delete(gone).unwrap();
        assert_eq!(recent(3).unwrap()["a"].len(), 3); // a1 moves up
        assert!(recent(9).unwrap()["a"].iter().all(|m| m.id != Some(gone)));
        clear("a").unwrap();
        assert!(!recent(3).unwrap().contains_key("a"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
