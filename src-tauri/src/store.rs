use parking_lot::Mutex;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;

pub struct Store {
    db: Mutex<Connection>,
}

#[derive(Serialize, Clone, Debug)]
pub struct HistoryRow {
    pub id: i64,
    pub ts: i64,
    pub app: String,
    pub title: String,
    pub raw: String,
    pub text: String,
    pub lang: String,
    pub style: String,
    pub ms: i64,
    pub duration_ms: i64,
    pub words: i64,
    pub audio: Option<String>,
    pub edited: String,
}

#[derive(Serialize, Default, Clone, Debug)]
pub struct Stats {
    pub total_words: i64,
    pub total_dictations: i64,
    pub words_today: i64,
    pub dictations_today: i64,
    pub avg_ms: i64,
    pub total_duration_ms: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct DictEntry {
    pub id: i64,
    pub phrase: String,
    pub replacement: String,
    pub enabled: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct SnippetEntry {
    pub id: i64,
    pub trigger: String,
    pub expansion: String,
    pub enabled: bool,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, String> {
        let c = Connection::open(path).map_err(|e| e.to_string())?;
        c.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                app TEXT DEFAULT '',
                title TEXT DEFAULT '',
                raw TEXT DEFAULT '',
                text TEXT DEFAULT '',
                lang TEXT DEFAULT '',
                style TEXT DEFAULT '',
                ms INTEGER DEFAULT 0,
                duration_ms INTEGER DEFAULT 0,
                words INTEGER DEFAULT 0,
                audio TEXT,
                edited TEXT DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS idx_history_ts ON history(ts DESC);
            CREATE TABLE IF NOT EXISTS dictionary (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                phrase TEXT NOT NULL,
                replacement TEXT DEFAULT '',
                enabled INTEGER DEFAULT 1,
                created INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS snippets (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                trigger TEXT NOT NULL,
                expansion TEXT DEFAULT '',
                enabled INTEGER DEFAULT 1,
                created INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS learn_candidates (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                old TEXT NOT NULL,
                new TEXT NOT NULL,
                old_l TEXT NOT NULL,
                new_l TEXT NOT NULL,
                count INTEGER DEFAULT 0,
                created INTEGER NOT NULL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_learn_pair ON learn_candidates(old_l, new_l);
            "#,
        )
        .map_err(|e| e.to_string())?;
        // Migrate older databases that predate the edited column.
        let _ = c.execute_batch("ALTER TABLE history ADD COLUMN edited TEXT DEFAULT '';");
        Ok(Store { db: Mutex::new(c) })
    }

    // ---------- history ----------

    #[allow(clippy::too_many_arguments)]
    pub fn add_history(
        &self,
        ts: i64,
        app: &str,
        title: &str,
        raw: &str,
        text: &str,
        lang: &str,
        style: &str,
        ms: i64,
        duration_ms: i64,
        words: i64,
        audio: Option<&str>,
    ) -> Result<i64, String> {
        let c = self.db.lock();
        c.execute(
            "INSERT INTO history (ts, app, title, raw, text, lang, style, ms, duration_ms, words, audio)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![ts, app, title, raw, text, lang, style, ms, duration_ms, words, audio],
        )
        .map_err(|e| e.to_string())?;
        Ok(c.last_insert_rowid())
    }

    pub fn list_history(&self, query: &str) -> Result<Vec<HistoryRow>, String> {
        let c = self.db.lock();
        let q = query.trim();
        let map = |r: &rusqlite::Row| -> rusqlite::Result<HistoryRow> {
            Ok(HistoryRow {
                id: r.get(0)?,
                ts: r.get(1)?,
                app: r.get(2)?,
                title: r.get(3)?,
                raw: r.get(4)?,
                text: r.get(5)?,
                lang: r.get(6)?,
                style: r.get(7)?,
                ms: r.get(8)?,
                duration_ms: r.get(9)?,
                words: r.get(10)?,
                audio: r.get(11)?,
                edited: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
            })
        };
        let rows: Vec<HistoryRow> = if q.is_empty() {
            let mut st = c
                .prepare("SELECT id,ts,app,title,raw,text,lang,style,ms,duration_ms,words,audio,edited FROM history ORDER BY ts DESC LIMIT 300")
                .map_err(|e| e.to_string())?;
            let it = st.query_map([], map).map_err(|e| e.to_string())?;
            it.filter_map(|r| r.ok()).collect()
        } else {
            let pat = format!("%{}%", q);
            let mut st = c
                .prepare("SELECT id,ts,app,title,raw,text,lang,style,ms,duration_ms,words,audio,edited FROM history WHERE text LIKE ?1 OR edited LIKE ?1 OR raw LIKE ?1 OR app LIKE ?1 OR title LIKE ?1 ORDER BY ts DESC LIMIT 300")
                .map_err(|e| e.to_string())?;
            let it = st.query_map([&pat], map).map_err(|e| e.to_string())?;
            it.filter_map(|r| r.ok()).collect()
        };
        Ok(rows)
    }

    pub fn history_audio(&self, id: i64) -> Option<String> {
        let c = self.db.lock();
        c.query_row("SELECT audio FROM history WHERE id = ?1", [id], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
    }

    pub fn get_history_row(&self, id: i64) -> Option<HistoryRow> {
        let c = self.db.lock();
        c.query_row(
            "SELECT id,ts,app,title,raw,text,lang,style,ms,duration_ms,words,audio,edited FROM history WHERE id = ?1",
            [id],
            |r| {
                Ok(HistoryRow {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    app: r.get(2)?,
                    title: r.get(3)?,
                    raw: r.get(4)?,
                    text: r.get(5)?,
                    lang: r.get(6)?,
                    style: r.get(7)?,
                    ms: r.get(8)?,
                    duration_ms: r.get(9)?,
                    words: r.get(10)?,
                    audio: r.get(11)?,
                    edited: r.get::<_, Option<String>>(12)?.unwrap_or_default(),
                })
            },
        )
        .ok()
    }

    pub fn set_history_edited(&self, id: i64, edited: &str) -> Result<(), String> {
        let c = self.db.lock();
        c.execute("UPDATE history SET edited = ?1 WHERE id = ?2", params![edited, id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_history(&self, id: i64) -> Result<(), String> {
        let c = self.db.lock();
        c.execute("DELETE FROM history WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<(), String> {
        let c = self.db.lock();
        c.execute("DELETE FROM history", []).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn stats(&self) -> Result<Stats, String> {
        let c = self.db.lock();
        let (total_words, total_dictations, avg_ms, total_duration_ms): (i64, i64, f64, i64) = c
            .query_row(
                "SELECT COALESCE(SUM(words),0), COUNT(*), COALESCE(AVG(ms),0), COALESCE(SUM(duration_ms),0) FROM history",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(|e| e.to_string())?;
        let (words_today, dictations_today): (i64, i64) = c
            .query_row(
                "SELECT COALESCE(SUM(words),0), COUNT(*) FROM history WHERE ts >= CAST(strftime('%s','now','localtime','start of day','utc') AS INTEGER) * 1000",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0, 0));
        Ok(Stats {
            total_words,
            total_dictations,
            words_today,
            dictations_today,
            avg_ms: avg_ms.round() as i64,
            total_duration_ms,
        })
    }

    // ---------- dictionary ----------

    pub fn list_dictionary(&self) -> Vec<DictEntry> {
        let c = self.db.lock();
        let mut st = match c.prepare("SELECT id, phrase, replacement, enabled FROM dictionary ORDER BY created DESC, id DESC") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let it = st.query_map([], |r| {
            Ok(DictEntry {
                id: r.get(0)?,
                phrase: r.get(1)?,
                replacement: r.get(2)?,
                enabled: r.get::<_, i64>(3)? != 0,
            })
        });
        match it {
            Ok(rows) => rows.filter_map(|r| r.ok()).collect(),
            Err(_) => vec![],
        }
    }

    /// Insert a dictionary entry unless the phrase already exists (case-insensitive). Returns true if added.
    pub fn add_dictionary_if_missing(&self, phrase: &str, replacement: &str) -> Result<bool, String> {
        let phrase = phrase.trim();
        let replacement = replacement.trim();
        if phrase.is_empty() {
            return Ok(false);
        }
        let c = self.db.lock();
        let exists: i64 = c
            .query_row("SELECT COUNT(*) FROM dictionary WHERE lower(phrase) = lower(?1)", [phrase], |r| r.get(0))
            .unwrap_or(0);
        if exists > 0 {
            return Ok(false);
        }
        c.execute(
            "INSERT INTO dictionary (phrase, replacement, enabled, created) VALUES (?1,?2,1,?3)",
            params![phrase, replacement, now_ms()],
        )
        .map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Auto-learn: count misheard -> corrected pairs; when a pair is seen twice, turn it into a
    /// dictionary replacement rule (old -> new) plus a bias phrase for the corrected wording.
    /// Returns the pairs promoted in this call.
    pub fn auto_learn(&self, pairs: &[(String, String)]) -> Vec<String> {
        // One transaction per call so a crash mid-way cannot leave a rule without its candidate
        // cleanup (or a half-written bias phrase).
        let mut guard = self.db.lock();
        let tx = match guard.transaction() {
            Ok(t) => t,
            Err(e) => {
                crate::log_line(&format!("autolearn: could not start transaction: {e}"));
                return Vec::new();
            }
        };
        let mut added: Vec<String> = Vec::new();
        for (old, new) in pairs {
            // Already covered by a dictionary phrase? Nothing to learn.
            let exists: i64 = tx
                .query_row("SELECT COUNT(*) FROM dictionary WHERE lower(phrase) = lower(?1)", [old], |r| r.get(0))
                .unwrap_or(0);
            if exists > 0 {
                continue;
            }
            let count: i64 = tx
                .query_row(
                    "SELECT count FROM learn_candidates WHERE old_l = lower(?1) AND new_l = lower(?2)",
                    params![old, new],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if count + 1 >= 2 {
                if tx.execute(
                    "INSERT INTO dictionary (phrase, replacement, enabled, created) VALUES (?1,?2,1,?3)",
                    params![old, new, now_ms()],
                )
                .is_ok()
                {
                    let bias_exists: i64 = tx
                        .query_row("SELECT COUNT(*) FROM dictionary WHERE lower(phrase) = lower(?1)", [new], |r| r.get(0))
                        .unwrap_or(0);
                    if bias_exists == 0 && new.split_whitespace().count() <= 2 {
                        let _ = tx.execute(
                            "INSERT INTO dictionary (phrase, replacement, enabled, created) VALUES (?1,'',1,?2)",
                            params![new, now_ms() + 1],
                        );
                    }
                    added.push(format!("{old} -> {new}"));
                }
                let _ = tx.execute(
                    "DELETE FROM learn_candidates WHERE old_l = lower(?1) AND new_l = lower(?2)",
                    params![old, new],
                );
            } else if count == 0 {
                let _ = tx.execute(
                    "INSERT INTO learn_candidates (old, new, old_l, new_l, count, created) VALUES (?1,?2,lower(?1),lower(?2),1,?3)",
                    params![old, new, now_ms()],
                );
            } else {
                let _ = tx.execute(
                    "UPDATE learn_candidates SET count = count + 1 WHERE old_l = lower(?1) AND new_l = lower(?2)",
                    params![old, new],
                );
            }
        }
        if let Err(e) = tx.commit() {
            crate::log_line(&format!("autolearn: commit failed: {e}"));
            return Vec::new();
        }
        added
    }

    pub fn add_dictionary(&self, phrase: &str, replacement: &str) -> Result<(), String> {
        let c = self.db.lock();
        c.execute(
            "INSERT INTO dictionary (phrase, replacement, enabled, created) VALUES (?1,?2,1,?3)",
            params![phrase.trim(), replacement.trim(), now_ms()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_dictionary(&self, id: i64, phrase: &str, replacement: &str, enabled: bool) -> Result<(), String> {
        let c = self.db.lock();
        c.execute(
            "UPDATE dictionary SET phrase = ?1, replacement = ?2, enabled = ?3 WHERE id = ?4",
            params![phrase.trim(), replacement.trim(), enabled as i64, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_dictionary(&self, id: i64) -> Result<(), String> {
        let c = self.db.lock();
        c.execute("DELETE FROM dictionary WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---------- snippets ----------

    pub fn list_snippets(&self) -> Vec<SnippetEntry> {
        let c = self.db.lock();
        let mut st = match c.prepare("SELECT id, trigger, expansion, enabled FROM snippets ORDER BY created DESC, id DESC") {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let it = st.query_map([], |r| {
            Ok(SnippetEntry {
                id: r.get(0)?,
                trigger: r.get(1)?,
                expansion: r.get(2)?,
                enabled: r.get::<_, i64>(3)? != 0,
            })
        });
        match it {
            Ok(rows) => rows.filter_map(|r| r.ok()).collect(),
            Err(_) => vec![],
        }
    }

    pub fn add_snippet(&self, trigger: &str, expansion: &str) -> Result<(), String> {
        let c = self.db.lock();
        c.execute(
            "INSERT INTO snippets (trigger, expansion, enabled, created) VALUES (?1,?2,1,?3)",
            params![trigger.trim(), expansion.trim(), now_ms()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn update_snippet(&self, id: i64, trigger: &str, expansion: &str, enabled: bool) -> Result<(), String> {
        let c = self.db.lock();
        c.execute(
            "UPDATE snippets SET trigger = ?1, expansion = ?2, enabled = ?3 WHERE id = ?4",
            params![trigger.trim(), expansion.trim(), enabled as i64, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_snippet(&self, id: i64) -> Result<(), String> {
        let c = self.db.lock();
        c.execute("DELETE FROM snippets WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("murmur-test-{}-{}-{}", name, std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("history.db")).unwrap();
        (store, dir)
    }

    #[test]
    fn auto_learn_promotes_only_on_second_sighting() {
        let (store, dir) = temp_store("autolearn");
        let pair = vec![("composer".to_string(), "computer".to_string())];
        // First sighting only records a candidate.
        assert!(store.auto_learn(&pair).is_empty());
        assert!(store.list_dictionary().is_empty());
        // Second sighting promotes it to a replacement rule plus a bias phrase.
        assert_eq!(store.auto_learn(&pair), vec!["composer -> computer".to_string()]);
        let dict = store.list_dictionary();
        assert!(dict.iter().any(|d| d.phrase == "composer" && d.replacement == "computer"));
        assert!(dict.iter().any(|d| d.phrase == "computer" && d.replacement.is_empty()));
        // Once the rule exists, nothing further is added.
        assert!(store.auto_learn(&pair).is_empty());
        assert_eq!(store.list_dictionary().len(), 2);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
