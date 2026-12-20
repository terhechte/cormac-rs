//! Read-only provider discovery and Cormac's local, rebuildable search index.
pub mod sessions;
use cormac_core::{Filter, Hit, PAGE};
use normalize_chat_sessions::ContentBlock;
use rusqlite::{Connection, OptionalExtension, Result, params};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub struct Index(Connection);
/// The private ACP store survives deletion of the rebuildable provider index.
/// A single writer assigns versions so retried imports never replace newer text.
pub struct Archive {
    store: Connection,
    index: Index,
}
impl Archive {
    pub fn open(dir: &Path) -> Result<Self> {
        let store = Connection::open(dir.join("conversations.db"))?;
        store.execute_batch(
            "CREATE TABLE IF NOT EXISTS chats(
          key TEXT PRIMARY KEY, source TEXT, date TEXT, folder TEXT, session TEXT,
          launch TEXT, body TEXT, version INTEGER NOT NULL
        )",
        )?;
        let index = Index::open(&dir.join("sessions.db"))?;
        let archive = Self { store, index };
        archive.recover()?;
        Ok(archive)
    }

    fn recover(&self) -> Result<()> {
        let mut query = self
            .store
            .prepare("SELECT key,source,date,folder,session,launch,version FROM chats")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let hit = Hit {
                key: row.get(0)?,
                source: row.get(1)?,
                date: row.get(2)?,
                folder: row.get(3)?,
                session: row.get(4)?,
                launch: row.get(5)?,
                ..Default::default()
            };
            let version = row.get::<_, i64>(6)?.to_string();
            let known = self
                .index
                .0
                .query_row("SELECT stamp FROM docs WHERE key=?", [&hit.key], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?;
            if known.as_ref() != Some(&version) {
                let body: String = self.store.query_row(
                    "SELECT body FROM chats WHERE key=?",
                    [&hit.key],
                    |r| r.get(0),
                )?;
                self.index.put(&hit, &body, "", &version)?;
            }
        }
        Ok(())
    }

    pub fn save(&self, mut hit: Hit, body: &str) -> Result<()> {
        if body.trim().is_empty() {
            return Ok(());
        }
        let (date, version): (String, i64) = self.store.query_row(
            "INSERT INTO chats VALUES(?,?,datetime('now'),?,?,?,?,1)
             ON CONFLICT(key) DO UPDATE SET body=excluded.body,date=excluded.date,version=version+1
             RETURNING date,version",
            params![
                hit.key,
                hit.source,
                hit.folder,
                hit.session,
                hit.launch,
                body
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        hit.date = date;
        self.index.put(&hit, body, "", &version.to_string())
    }
}
fn stamp(path: &Path) -> String {
    std::fs::metadata(path).ok().map_or_else(String::new, |m| {
        format!("{}:{:?}", m.len(), m.modified().ok())
    })
}
impl Index {
    pub fn open(path: &Path) -> Result<Self> {
        let c = Connection::open(path)?;
        c.busy_timeout(Duration::from_secs(3))?;
        c.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS docs(key TEXT PRIMARY KEY, source TEXT, date TEXT, folder TEXT,session TEXT,launch TEXT,path TEXT,stamp TEXT);
        CREATE INDEX IF NOT EXISTS by_path ON docs(path);
        CREATE VIRTUAL TABLE IF NOT EXISTS text USING fts5(body,tokenize='unicode61');")?;
        Ok(Self(c))
    }
    pub fn put(&self, h: &Hit, body: &str, path: &str, modified: &str) -> Result<()> {
        if body.trim().is_empty() {
            return Ok(());
        }
        let tx = self.0.unchecked_transaction()?;
        let id:i64=tx.query_row("INSERT INTO docs VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(key) DO UPDATE SET date=excluded.date,folder=excluded.folder,stamp=excluded.stamp,path=excluded.path RETURNING rowid",
            params![h.key,h.source,h.date,h.folder,h.session,h.launch,path,modified],|r|r.get(0))?;
        tx.execute(
            "INSERT OR REPLACE INTO text(rowid,body) VALUES(?,?)",
            params![id, body],
        )?;
        tx.commit()
    }
    pub fn refresh(
        &self,
        home: &Path,
        projects: &[PathBuf],
        cancel: impl Fn() -> bool,
        progress: impl Fn(usize),
    ) -> Result<usize> {
        let mut count = 0;
        let mut failed = None;
        let warnings = sessions::scan(
            home,
            projects,
            |path| {
                self.0
                    .query_row(
                        "SELECT stamp FROM docs WHERE path=? LIMIT 1",
                        [path.to_string_lossy()],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                    .ok()
                    .flatten()
                    != Some(stamp(path))
            },
            |s| {
                let path = s.path.to_string_lossy().to_string();
                let id = s.metadata.session_id.unwrap_or_default();
                let key = format!("{}:{}:{}", s.format, path, id);
                let date = s.metadata.timestamp.unwrap_or_default();
                let date = if date.bytes().all(|b| b.is_ascii_digit()) {
                    let seconds =
                        date.get(..10)
                            .and_then(|d| d.parse::<i64>().ok())
                            .or_else(|| {
                                std::fs::metadata(&s.path)
                                    .ok()?
                                    .modified()
                                    .ok()?
                                    .duration_since(UNIX_EPOCH)
                                    .ok()
                                    .map(|s| s.as_secs() as i64)
                            });
                    self.0
                        .query_row(
                            "SELECT coalesce(datetime(?,'unixepoch'),'')",
                            [seconds],
                            |r| r.get(0),
                        )
                        .unwrap_or_default()
                } else {
                    date
                };
                let hit = Hit {
                    key,
                    source: s.format,
                    session: id,
                    date,
                    folder: s.metadata.project.unwrap_or_default(),
                    ..Default::default()
                };
                let mut body = String::new();
                for message in s.turns.into_iter().flat_map(|t| t.messages) {
                    for block in message.content {
                        if let ContentBlock::Text { text } = block {
                            body.push_str(&format!("{:?}  {}\n\n", message.role, text));
                        }
                    }
                }
                if let Err(e) = self.put(&hit, &body, &path, &stamp(&s.path)) {
                    failed = Some(e)
                }
                count += 1;
                if count % 50 == 0 {
                    progress(count)
                }
            },
            &cancel,
        );
        if let Some(e) = failed {
            return Err(e);
        }
        if !cancel() {
            let mut query = self
                .0
                .prepare("SELECT rowid,path FROM docs WHERE path<>''")?;
            let deleted = query
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .flatten()
                .filter(|(_, path)| matches!(Path::new(path).try_exists(), Ok(false)))
                .collect::<Vec<_>>();
            drop(query);
            for (id, _) in deleted {
                let tx = self.0.unchecked_transaction()?;
                tx.execute("DELETE FROM text WHERE rowid=?", [id])?;
                tx.execute("DELETE FROM docs WHERE rowid=?", [id])?;
                tx.commit()?;
            }
        }
        Ok(warnings)
    }
    pub fn transcript(&self, key: &str) -> Result<String> {
        self.0.query_row(
            "SELECT body FROM docs JOIN text ON docs.rowid=text.rowid WHERE key=?",
            [key],
            |r| r.get(0),
        )
    }
    pub fn search(&self, f: &Filter) -> Result<Vec<Hit>> {
        let term = f
            .query
            .split_whitespace()
            .map(|t| format!("\"{}\"*", t.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" ");
        let (snippet, condition) = if term.is_empty() {
            ("substr(body,1,160)", "?1=''")
        } else {
            ("snippet(text,0,'‹','›','…',24)", "text MATCH ?1")
        };
        let sql=format!("SELECT key,source,date,folder,session,launch,{snippet} FROM docs JOIN text ON docs.rowid=text.rowid
            WHERE {condition} AND instr(lower(folder),lower(?2))>0 AND instr(lower(source),lower(?3))>0 AND date>=?4
            ORDER BY date DESC,key LIMIT ?5 OFFSET ?6");
        let mut q = self.0.prepare(&sql)?;
        q.query_map(
            params![
                term,
                f.project,
                f.provider,
                f.since,
                PAGE as i64,
                f.page as i64 * PAGE as i64
            ],
            |r| {
                Ok(Hit {
                    key: r.get(0)?,
                    source: r.get(1)?,
                    date: r.get(2)?,
                    folder: r.get(3)?,
                    session: r.get(4)?,
                    launch: r.get(5)?,
                    snippet: r.get(6)?,
                })
            },
        )?
        .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rebuild_acp_index() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let db = Archive::open(dir.path())?;
        let hit = Hit {
            key: "acp:one".into(),
            ..Default::default()
        };
        db.save(hit.clone(), "first")?;
        db.save(hit, "first and second")?;
        drop(db);
        std::fs::rename(dir.path().join("sessions.db"), dir.path().join("old.db")).unwrap();
        let recovered = Archive::open(dir.path())?;
        assert_eq!(recovered.index.transcript("acp:one")?, "first and second");
        Ok(())
    }

    #[test]
    fn global_and_replay() -> Result<()> {
        let dir = tempfile::tempdir().unwrap();
        let db = Index::open(&dir.path().join("history"))?;
        let mut filter = Filter {
            query: "héllo".into(),
            ..Default::default()
        };
        let hit = Hit {
            key: "one".into(),
            folder: "/deleted".into(),
            ..Default::default()
        };
        for _ in 0..2 {
            db.put(&hit, "Héllo world", "", "")?
        }
        assert_eq!(db.search(&filter)?.len(), 1);
        assert!(db.search(&filter)?[0].snippet.contains("‹Héllo›"));
        filter.project = "elsewhere".into();
        assert!(db.search(&filter)?.is_empty());
        assert_eq!(db.transcript("one")?, "Héllo world");
        Ok(())
    }
}
