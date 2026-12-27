use crate::pack::{Difficulty, Draft, Question};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{HashMap, VecDeque},
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;

pub type ReceiptKey = (String, String);
type Receipts = VecDeque<(ReceiptKey, u64)>;
pub const RECEIPT_LIMIT: usize = 4096;
pub const JOURNAL_PAGE: u64 = 100;
type StoreError = Box<dyn std::error::Error + Send + Sync>;

pub struct SavedRoom {
    pub state: Vec<u8>,
    pub pack: Option<Arc<Draft>>,
    pub receipts: Receipts,
}

pub struct LiveStore {
    connection: Mutex<Connection>,
    timer_connection: Mutex<Connection>,
    path: PathBuf,
    _lock: File,
}

impl LiveStore {
    pub fn open(
        folder: &Path,
    ) -> Result<(Self, Option<SavedRoom>), Box<dyn std::error::Error + Send + Sync>> {
        let lock = private_file(&folder.join("live.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(format!(
                    "Другой сервер SelfGame уже использует каталог {}. Откройте запущенную игру или остановите первый сервер перед повторным запуском.",
                    folder.display()
                ).into());
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        let path = folder.join("live.sqlite3");
        private_file(&path)?;
        let connection = Connection::open(&path)?;
        connection.busy_timeout(Duration::from_secs(1))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS room (id INTEGER PRIMARY KEY CHECK (id = 1), state BLOB NOT NULL, pack BLOB);
             CREATE TABLE IF NOT EXISTS room_pack (id INTEGER PRIMARY KEY CHECK (id = 1), body BLOB NOT NULL);
             INSERT INTO room_pack SELECT id, pack FROM room WHERE pack IS NOT NULL
                 ON CONFLICT (id) DO UPDATE SET body = excluded.body;
             UPDATE room SET pack = NULL WHERE pack IS NOT NULL;
             CREATE TABLE IF NOT EXISTS receipts (
               seq INTEGER PRIMARY KEY, player TEXT NOT NULL, command TEXT NOT NULL, revision INTEGER NOT NULL,
               UNIQUE (player, command)
             );
             CREATE TABLE IF NOT EXISTS question_history (
               question TEXT PRIMARY KEY, plays INTEGER NOT NULL, last_seen INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS history_seen ON question_history(last_seen);
             CREATE TABLE IF NOT EXISTS journal (
               seq INTEGER PRIMARY KEY, game TEXT NOT NULL, body BLOB NOT NULL
             );
             COMMIT;",
        )?;
        let saved = connection
            .query_row(
                "SELECT state, body FROM room LEFT JOIN room_pack USING (id) WHERE room.id=1",
                [],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
            )
            .optional()?
            .map(
                |(state, pack)| -> Result<_, Box<dyn std::error::Error + Send + Sync>> {
                    let pack = pack
                        .map(|bytes| serde_json::from_slice(&bytes).map(Arc::new))
                        .transpose()?;
                    let receipts = connection
                        .prepare("SELECT player, command, revision FROM receipts ORDER BY seq")?
                        .query_map([], |row| {
                            Ok(((row.get(0)?, row.get(1)?), row.get::<_, i64>(2)?))
                        })?
                        .map(|row| {
                            let (key, revision) = row?;
                            Ok((key, u64::try_from(revision)?))
                        })
                        .collect::<Result<_, Box<dyn std::error::Error + Send + Sync>>>()?;
                    Ok(SavedRoom {
                        state,
                        pack,
                        receipts,
                    })
                },
            )
            .transpose()?;
        let timer_connection = Connection::open(&path)?;
        timer_connection.busy_timeout(Duration::ZERO)?;
        timer_connection.pragma_update(None, "synchronous", "FULL")?;
        Ok((
            Self {
                connection: Mutex::new(connection),
                timer_connection: Mutex::new(timer_connection),
                path,
                _lock: lock,
            },
            saved,
        ))
    }

    pub fn history(&self) -> rusqlite::Result<HashMap<Uuid, (u64, u64)>> {
        let db = self.connection.lock().unwrap();
        let mut stmt = db.prepare("SELECT question,plays,last_seen FROM question_history")?;
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64),
            ))
        })?
        .map(|row| {
            let (id, rank) = row?;
            Ok((
                Uuid::parse_str(&id).map_err(|_| rusqlite::Error::InvalidQuery)?,
                rank,
            ))
        })
        .collect()
    }

    pub fn save_timer(&self, previous: &[u8], state: &[u8]) -> rusqlite::Result<bool> {
        let db = self.timer_connection.lock().unwrap();
        // A newer game command may have committed while this checkpoint was being prepared.
        let result = db.execute(
            "UPDATE room SET state=?1 WHERE id=1 AND state=?2",
            params![state, previous],
        );
        match result {
            Ok(rows) => Ok(rows == 1),
            Err(rusqlite::Error::SqliteFailure(error, _))
                if matches!(
                    error.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    pub fn save(
        &self,
        state: Arc<[u8]>,
        pack: Option<Arc<Draft>>,
        replace_pack: bool,
        receipt: Option<(ReceiptKey, u64)>,
        journal: Option<(Uuid, Vec<serde_json::Value>, Vec<Uuid>)>,
        replace_game: bool,
    ) -> Result<(), StoreError> {
        let pack = pack
            .filter(|_| replace_pack)
            .map(|pack| serde_json::to_vec(&*pack))
            .transpose()?;
        let mut db = self.connection.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO room (id, state) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET state=excluded.state",
            [state.as_ref()],
        )?;
        if replace_pack {
            if let Some(pack) = pack {
                tx.execute(
                    "INSERT INTO room_pack (id, body) VALUES (1, ?1)
                     ON CONFLICT (id) DO UPDATE SET body=excluded.body",
                    [pack],
                )?;
            } else {
                tx.execute("DELETE FROM room_pack WHERE id=1", [])?;
            }
        }
        if let Some(((player, command), revision)) = receipt {
            tx.execute(
                "INSERT INTO receipts (player, command, revision) VALUES (?, ?, ?)",
                params![player, command, i64::try_from(revision)?],
            )?;
            tx.execute(
                "DELETE FROM receipts WHERE seq <= (SELECT max(seq) - ? FROM receipts)",
                [i64::try_from(RECEIPT_LIMIT)?],
            )?;
        }
        if replace_game {
            tx.execute("DELETE FROM journal", [])?;
        }
        if let Some((game, entries, opened)) = journal {
            for id in opened {
                tx.execute("INSERT INTO question_history VALUES (?1,1,(SELECT coalesce(max(last_seen),0)+1 FROM question_history))
                    ON CONFLICT(question) DO UPDATE SET plays=plays+1,last_seen=excluded.last_seen",[id.to_string()])?;
            }
            let mut insert = tx.prepare_cached("INSERT INTO journal (game, body) VALUES (?, ?)")?;
            let game = game.to_string();
            for entry in entries {
                insert.execute(params![game, serde_json::to_vec(&entry)?])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn journal(&self, game: Uuid, offset: u64) -> Result<Vec<serde_json::Value>, StoreError> {
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(1))?;
        let mut query =
            db.prepare("SELECT body FROM journal WHERE seq > ? AND game = ? ORDER BY seq LIMIT ?")?;
        query
            .query_map(
                params![
                    i64::try_from(offset)?,
                    game.to_string(),
                    i64::try_from(JOURNAL_PAGE)?
                ],
                |row| row.get::<_, Vec<u8>>(0),
            )?
            .map(|row| Ok(serde_json::from_slice(&row?)?))
            .collect()
    }
}

fn private_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

pub fn restore_question(
    question: &mut Question,
    catalog: &HashMap<Uuid, &Question>,
) -> Result<(), &'static str> {
    *question = (*catalog
        .get(&question.id)
        .ok_or("live game references a missing question")?)
    .clone();
    Ok(())
}

fn reference(id: Uuid) -> Question {
    Question {
        id,
        difficulty: Difficulty::Easy,
        slot: None,
        prompt: String::new(),
        answer: String::new(),
        prompt_explanation: String::new(),
        text_styles: Default::default(),
        explanation: String::new(),
        single_answer: false,
        special_final: false,
        final_hints: None,
        quiz: None,
        prompt_photo: None,
        answer_photo: None,
        prompt_mime: None,
        answer_mime: None,
        prompt_clip: None,
        answer_clip: None,
        cutoff_ms: None,
    }
}

pub mod question_id {
    use super::*;

    pub fn serialize<S: Serializer>(question: &Question, serializer: S) -> Result<S::Ok, S::Error> {
        question.id.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Question, D::Error> {
        Uuid::deserialize(deserializer).map(reference)
    }
}

pub mod question_bank {
    use super::*;

    pub fn serialize<S: Serializer>(
        bank: &[(String, Vec<Question>)],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        bank.iter()
            .map(|(name, questions)| (name, questions.iter().map(|q| q.id).collect::<Vec<_>>()))
            .collect::<Vec<_>>()
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<(String, Vec<Question>)>, D::Error> {
        Vec::<(String, Vec<Uuid>)>::deserialize(deserializer).map(|bank| {
            bank.into_iter()
                .map(|(name, ids)| (name, ids.into_iter().map(reference).collect()))
                .collect()
        })
    }
}

pub mod created_at {
    use super::*;

    pub fn serialize<S: Serializer>(born: &Instant, serializer: S) -> Result<S::Ok, S::Error> {
        let elapsed = born.elapsed();
        let time = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .saturating_sub(elapsed);
        time.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Instant, D::Error> {
        let time = Duration::deserialize(deserializer)?;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let age = now.saturating_sub(time).min(Duration::from_secs(3600));
        let now = Instant::now();
        Ok(now.checked_sub(age).unwrap_or(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_server_explains_lock_and_allows_restart() -> Result<(), StoreError> {
        let folder = tempfile::tempdir()?;
        let (store, _) = LiveStore::open(folder.path())?;
        let error = LiveStore::open(folder.path()).err().expect("second server");
        assert!(error.to_string().contains("Другой сервер SelfGame"));
        drop(store);
        LiveStore::open(folder.path())?;
        Ok(())
    }

    #[test]
    fn history_survives_restart_and_journal_reset() -> Result<(), StoreError> {
        let folder = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let (store, _) = LiveStore::open(folder.path())?;
        for _ in 0..2 {
            store.save(
                b"state".as_slice().into(),
                None,
                false,
                None,
                Some((Uuid::new_v4(), vec![], vec![id])),
                true,
            )?;
        }
        drop(store);
        let (store, _) = LiveStore::open(folder.path())?;
        assert_eq!(store.history()?[&id], (2, 2));
        Ok(())
    }

    #[test]
    fn timer_checkpoint_skips_busy_database_and_stale_state() -> Result<(), StoreError> {
        let folder = tempfile::tempdir()?;
        let (store, _) = LiveStore::open(folder.path())?;
        store.save(b"phase-a".as_slice().into(), None, false, None, None, false)?;
        let mut writer = Connection::open(&store.path)?;
        let transaction =
            writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        assert!(!store.save_timer(b"phase-a", b"timer-a")?);
        transaction.rollback()?;
        assert!(store.save_timer(b"phase-a", b"timer-a")?);
        store.save(b"phase-b".as_slice().into(), None, false, None, None, false)?;
        assert!(!store.save_timer(b"timer-a", b"stale-timer")?);
        drop(store);
        let (_, loaded) = LiveStore::open(folder.path())?;
        assert_eq!(loaded.unwrap().state, b"phase-b");
        Ok(())
    }

    #[test]
    fn checkpoints_do_not_rewrite_the_migrated_pack() -> Result<(), StoreError> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("live.sqlite3");
        let pack = Draft::new("x".repeat(2 * 1024 * 1024));
        {
            let db = Connection::open(&path)?;
            db.execute_batch(
                "CREATE TABLE room (id INTEGER PRIMARY KEY, state BLOB NOT NULL, pack BLOB)",
            )?;
            db.execute(
                "INSERT INTO room VALUES (1, ?1, ?2)",
                params![b"old", serde_json::to_vec(&pack)?],
            )?;
        }
        let (store, old) = LiveStore::open(folder.path())?;
        let old = old.unwrap();
        assert_eq!(old.state, b"old");
        assert_eq!(old.pack.as_ref().unwrap().id, pack.id);
        store
            .connection
            .lock()
            .unwrap()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        for n in 1..=20 {
            store.save(
                vec![0; n].into(),
                old.pack.clone(),
                false,
                None,
                None,
                false,
            )?;
        }
        let written = std::fs::metadata(folder.path().join("live.sqlite3-wal"))?.len();
        assert!(
            written < 512 * 1024,
            "small checkpoints wrote {written} bytes"
        );
        drop(store);
        let (store, latest) = LiveStore::open(folder.path())?;
        let latest = latest.unwrap();
        assert_eq!(latest.state, vec![0; 20]);
        assert_eq!(latest.pack.unwrap().id, pack.id);
        store.save(b"empty".as_slice().into(), None, true, None, None, false)?;
        drop(store);
        assert!(LiveStore::open(folder.path())?.1.unwrap().pack.is_none());
        Ok(())
    }
}
