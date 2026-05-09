# F7 数据持久化 实现计划

> **Goal:** SQLite 存储分析历史和 KV 配置。

---

## Task 1: Storage 实现

**File:** `src/storage.rs`（新建）

- [ ] **Step 1: 添加依赖**

```bash
cargo add rusqlite --features bundled
```

- [ ] **Step 2: lib.rs 声明**

```rust
pub mod storage;
pub use storage::{Storage, AnalysisRecord};
```

- [ ] **Step 3: 创建 src/storage.rs**

```rust
//! 数据存储模块
use rusqlite::{Connection, params};
use std::path::PathBuf;
use std::sync::Mutex;
use thiserror::Error;
use crate::llm::AnalysisResult;

#[derive(Error, Debug)]
pub enum StorageError {
    #[error("数据库错误: {0}")] DatabaseError(#[from] rusqlite::Error),
    #[error("锁错误")] LockError,
}

#[derive(Debug, Clone)]
pub struct AnalysisRecord {
    pub id: i64, pub code: String, pub name: String, pub summary: String,
    pub buy_price: Option<f64>, pub stop_loss: Option<f64>, pub target_price: Option<f64>,
    pub action: String, pub risk_level: String, pub raw_response: String, pub created_at: String,
}

pub struct Storage { conn: Mutex<Connection> }

impl Storage {
    pub fn new(db_path: Option<PathBuf>) -> Result<Self, StorageError> {
        let path = db_path.unwrap_or_else(|| { let mut p = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")); p.push("data.db"); p });
        let conn = Connection::open(&path)?;
        conn.execute("CREATE TABLE IF NOT EXISTS analysis_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT, code TEXT NOT NULL, name TEXT, summary TEXT,
            buy_price REAL, stop_loss REAL, target_price REAL, action TEXT, risk_level TEXT,
            raw_response TEXT, created_at TEXT DEFAULT (datetime('now', 'localtime'))
        )", [])?;
        conn.execute("CREATE INDEX IF NOT EXISTS idx_code ON analysis_history(code)", [])?;
        conn.execute("CREATE INDEX IF NOT EXISTS idx_created ON analysis_history(created_at)", [])?;
        conn.execute("CREATE TABLE IF NOT EXISTS config (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT DEFAULT (datetime('now', 'localtime')))", [])?;
        tracing::info!("数据库: {:?}", path);
        Ok(Storage { conn: Mutex::new(conn) })
    }

    pub fn save_analysis(&self, code: &str, result: &AnalysisResult) -> Result<i64, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;
        conn.execute("INSERT INTO analysis_history (code, name, summary, buy_price, stop_loss, target_price, action, risk_level, raw_response) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![code, result.name, result.summary, result.buy_price, result.stop_loss, result.target_price, result.action, result.risk_level, result.raw_response])?;
        Ok(conn.last_insert_rowid())
    }

    pub fn get_history(&self, code: Option<&str>, limit: u32) -> Result<Vec<AnalysisRecord>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;
        let mut records = Vec::new();
        let mapper = |row: &rusqlite::Row| -> rusqlite::Result<AnalysisRecord> {
            Ok(AnalysisRecord { id: row.get(0)?, code: row.get(1)?, name: row.get(2)?, summary: row.get(3)?,
                buy_price: row.get(4)?, stop_loss: row.get(5)?, target_price: row.get(6)?,
                action: row.get(7)?, risk_level: row.get(8)?, raw_response: row.get(9)?, created_at: row.get(10)? })
        };
        if let Some(c) = code {
            let mut s = conn.prepare("SELECT id,code,name,summary,buy_price,stop_loss,target_price,action,risk_level,raw_response,created_at FROM analysis_history WHERE code=?1 ORDER BY created_at DESC LIMIT ?2")?;
            for r in s.query_map(params![c, limit], mapper)? { records.push(r?); }
        } else {
            let mut s = conn.prepare("SELECT id,code,name,summary,buy_price,stop_loss,target_price,action,risk_level,raw_response,created_at FROM analysis_history ORDER BY created_at DESC LIMIT ?1")?;
            for r in s.query_map(params![limit], mapper)? { records.push(r?); }
        }
        Ok(records)
    }

    pub fn save_config(&self, key: &str, value: &str) -> Result<(), StorageError> {
        self.conn.lock().map_err(|_| StorageError::LockError)?.execute("INSERT OR REPLACE INTO config (key,value) VALUES (?1,?2)", params![key, value])?;
        Ok(())
    }

    pub fn get_config(&self, key: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;
        let mut s = conn.prepare("SELECT value FROM config WHERE key=?1")?;
        let mut rows = s.query(params![key])?;
        Ok(rows.next()?.map(|r| r.get(0).unwrap()))
    }
}
```

- [ ] **Step 4: 编译 + 手动验证**

```bash
cargo check
# 在 main.rs 的 run_analysis 中已有 storage.save_analysis 调用
cargo run -- -s 600519 --dry-run
cargo run -- history
```

Expected: 历史记录显示刚保存的分析结果。

- [ ] **Step 5: Commit**

```bash
git add -A && git commit -m "feat: add SQLite storage with analysis_history and config tables"
```
