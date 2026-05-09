//! 数据存储模块
//!
//! 使用 SQLite 存储分析历史和配置

use rusqlite::{Connection, params};
use std::path::PathBuf;
use std::sync::Mutex;
use thiserror::Error;

use crate::llm::AnalysisResult;

#[derive(Error, Debug)]
pub enum StorageError {
    #[error("数据库错误: {0}")]
    DatabaseError(#[from] rusqlite::Error),
    #[error("锁错误")]
    LockError,
}

/// 分析历史记录
#[derive(Debug, Clone)]
pub struct AnalysisRecord {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub summary: String,
    pub buy_price: Option<f64>,
    pub stop_loss: Option<f64>,
    pub target_price: Option<f64>,
    pub action: String,
    pub risk_level: String,
    pub raw_response: String,
    pub created_at: String,
}

/// 数据库管理器
pub struct Storage {
    conn: Mutex<Connection>,
}

impl Storage {
    /// 创建存储实例
    pub fn new(db_path: Option<PathBuf>) -> Result<Self, StorageError> {
        let path = db_path.unwrap_or_else(|| {
            // 优先放在当前工作目录，方便版本管理
            let mut path = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            path.push("data.db");
            path
        });

        tracing::info!("数据库路径: {:?}", path);

        let conn = Connection::open(&path)?;

        // 初始化表
        conn.execute(
            "CREATE TABLE IF NOT EXISTS analysis_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                code TEXT NOT NULL,
                name TEXT,
                summary TEXT,
                buy_price REAL,
                stop_loss REAL,
                target_price REAL,
                action TEXT,
                risk_level TEXT,
                raw_response TEXT,
                created_at TEXT DEFAULT (datetime('now', 'localtime'))
            )",
            [],
        )?;

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_code ON analysis_history(code)",
            [],
        )?;

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_created ON analysis_history(created_at)",
            [],
        )?;

        // 配置表
        conn.execute(
            "CREATE TABLE IF NOT EXISTS config (
                key TEXT PRIMARY KEY,
                value TEXT,
                updated_at TEXT DEFAULT (datetime('now', 'localtime'))
            )",
            [],
        )?;

        Ok(Storage {
            conn: Mutex::new(conn),
        })
    }

    /// 保存分析结果
    pub fn save_analysis(&self, code: &str, result: &AnalysisResult) -> Result<i64, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;

        conn.execute(
            "INSERT INTO analysis_history
             (code, name, summary, buy_price, stop_loss, target_price, action, risk_level, raw_response)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                code,
                result.name,
                result.summary,
                result.buy_price,
                result.stop_loss,
                result.target_price,
                result.action,
                result.risk_level,
                result.raw_response,
            ],
        )?;

        Ok(conn.last_insert_rowid())
    }

    /// 查询历史分析
    pub fn get_history(&self, code: Option<&str>, limit: u32) -> Result<Vec<AnalysisRecord>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;

        let mut records = Vec::new();

        let row_mapper = |row: &rusqlite::Row| -> rusqlite::Result<AnalysisRecord> {
            Ok(AnalysisRecord {
                id: row.get(0)?,
                code: row.get(1)?,
                name: row.get(2)?,
                summary: row.get(3)?,
                buy_price: row.get(4)?,
                stop_loss: row.get(5)?,
                target_price: row.get(6)?,
                action: row.get(7)?,
                risk_level: row.get(8)?,
                raw_response: row.get(9)?,
                created_at: row.get(10)?,
            })
        };

        match code {
            Some(c) => {
                let mut stmt = conn.prepare(
                    "SELECT id, code, name, summary, buy_price, stop_loss, target_price,
                     action, risk_level, raw_response, created_at
                     FROM analysis_history WHERE code = ?1 ORDER BY created_at DESC LIMIT ?2"
                )?;
                let rows = stmt.query_map(params![c, limit], row_mapper)?;
                for row in rows {
                    records.push(row?);
                }
            }
            None => {
                let mut stmt = conn.prepare(
                    "SELECT id, code, name, summary, buy_price, stop_loss, target_price,
                     action, risk_level, raw_response, created_at
                     FROM analysis_history ORDER BY created_at DESC LIMIT ?1"
                )?;
                let rows = stmt.query_map(params![limit], row_mapper)?;
                for row in rows {
                    records.push(row?);
                }
            }
        }

        Ok(records)
    }

    /// 删除历史记录
    pub fn delete_history(&self, id: i64) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;

        conn.execute("DELETE FROM analysis_history WHERE id = ?1", params![id])?;

        Ok(())
    }

    /// 清理历史记录
    pub fn clear_history(&self, code: Option<&str>) -> Result<u64, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;

        let affected = if let Some(c) = code {
            conn.execute("DELETE FROM analysis_history WHERE code = ?1", params![c])?
        } else {
            conn.execute("DELETE FROM analysis_history", [])?
        };

        Ok(affected as u64)
    }

    /// 保存配置
    pub fn save_config(&self, key: &str, value: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;

        conn.execute(
            "INSERT OR REPLACE INTO config (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;

        Ok(())
    }

    /// 读取配置
    pub fn get_config(&self, key: &str) -> Result<Option<String>, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::LockError)?;

        let mut stmt = conn.prepare("SELECT value FROM config WHERE key = ?1")?;
        let mut rows = stmt.query(params![key])?;

        if let Some(row) = rows.next()? {
            Ok(Some(row.get(0)?))
        } else {
            Ok(None)
        }
    }
}