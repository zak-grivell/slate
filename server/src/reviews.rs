use dioxus::prelude::{ServerFnError, ServerFnResult};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use slate_shared::{CardHistory, Grade, ReviewHistory, ReviewMode, ReviewSettings};
use std::{env, path::PathBuf, time::SystemTime};

const DAY: u64 = 86_400;

fn failure(error: impl std::fmt::Display) -> ServerFnError {
    eprintln!("Review history: {error}");
    ServerFnError::ServerError {
        message: "Review database unavailable".into(),
        code: 500,
        details: None,
    }
}

async fn database<T: Send + 'static>(
    operation: impl FnOnce(&Transaction) -> rusqlite::Result<T> + Send + 'static,
) -> ServerFnResult<T> {
    tokio::task::spawn_blocking(move || {
        let dir = env::var_os("SLATE_REVIEW_DIR")
            .map(PathBuf::from)
            .or_else(|| env::var_os("XDG_DATA_HOME").map(|p| PathBuf::from(p).join("slate")))
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share/slate")))
            .ok_or_else(|| failure("Missing data directory"))?;
        std::fs::create_dir_all(&dir).map_err(failure)?;
        let mut db = Connection::open(dir.join("reviews.sqlite3")).map_err(failure)?;
        transact(&mut db, operation).map_err(failure)
    })
    .await
    .map_err(failure)?
}

fn transact<T>(
    db: &mut Connection,
    operation: impl FnOnce(&Transaction) -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS reviews (
        card_id TEXT PRIMARY KEY, due INTEGER NOT NULL,
        interval_days INTEGER NOT NULL, missed INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS review_settings (
        id INTEGER PRIMARY KEY CHECK(id=1), group_name TEXT NOT NULL,
        mode TEXT NOT NULL, show_source INTEGER NOT NULL,
        speed INTEGER NOT NULL CHECK(speed BETWEEN 0 AND 4)
    )",
    )?;
    let value = operation(&tx)?;
    tx.commit()?;
    Ok(value)
}

fn read(row: &Row<'_>) -> rusqlite::Result<CardHistory> {
    Ok(CardHistory {
        due: row.get("due")?,
        interval_days: row.get("interval_days")?,
        missed: row.get("missed")?,
    })
}

fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn load(tx: &Transaction) -> rusqlite::Result<ReviewHistory> {
    tx.prepare("SELECT card_id,due,interval_days,missed FROM reviews")?
        .query_map([], |row| Ok((row.get(0)?, read(row)?)))?
        .collect()
}

pub async fn history() -> ServerFnResult<ReviewHistory> {
    database(load).await
}

fn load_settings(tx: &Transaction) -> rusqlite::Result<ReviewSettings> {
    tx.query_row(
        "SELECT group_name,mode,show_source,speed FROM review_settings WHERE id=1",
        [],
        |row| {
            Ok(ReviewSettings {
                group: row.get(0)?,
                mode: match row.get::<_, String>(1)?.as_str() {
                    "all" => ReviewMode::All,
                    "missed" => ReviewMode::Missed,
                    _ => ReviewMode::Spaced,
                },
                show_source: row.get(2)?,
                speed: row.get(3)?,
            })
        },
    )
    .optional()
    .map(Option::unwrap_or_default)
}

pub async fn settings() -> ServerFnResult<ReviewSettings> {
    database(load_settings).await
}

fn update_settings(tx: &Transaction, settings: &ReviewSettings, now: u64) -> rusqlite::Result<()> {
    let previous = load_settings(tx)?;
    let mode = match settings.mode {
        ReviewMode::All => "all",
        ReviewMode::Missed => "missed",
        ReviewMode::Spaced => "spaced",
    };
    tx.execute(
        "INSERT OR REPLACE INTO review_settings(id,group_name,mode,show_source,speed)
        VALUES (1,?1,?2,?3,?4)",
        params![settings.group, mode, settings.show_source, settings.speed],
    )?;
    if previous.speed != settings.speed {
        // Scale remaining time only. The stored interval remains in unscaled days.
        tx.execute(
            "UPDATE reviews SET due=?1 + max(1, ((due-?1)*?2)/?3) WHERE due>?1",
            params![now, 1_i64 << previous.speed, 1_i64 << settings.speed],
        )?;
    }
    Ok(())
}

fn now() -> u64 {
    SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs()
}

pub async fn save_settings(settings: ReviewSettings) -> ServerFnResult<ReviewHistory> {
    database(move |tx| {
        update_settings(tx, &settings, now())?;
        load(tx)
    })
    .await
}

#[cfg(test)]
fn record(tx: &Transaction, id: &str, grade: Grade, now: u64) -> rusqlite::Result<CardHistory> {
    record_at_speed(tx, id, grade, now, None)
}

fn record_at_speed(
    tx: &Transaction,
    id: &str,
    grade: Grade,
    now: u64,
    speed: Option<u8>,
) -> rusqlite::Result<CardHistory> {
    let mut settings = load_settings(tx)?;
    if let Some(speed) = speed {
        settings.speed = speed;
    }
    let mut h = tx
        .query_row(
            "SELECT due,interval_days,missed FROM reviews WHERE card_id=?1",
            [id],
            read,
        )
        .optional()?
        .unwrap_or_default();
    match grade {
        Grade::Again => {
            h = CardHistory {
                due: now + settings.delay(600),
                interval_days: 0,
                missed: true,
            }
        }
        Grade::Medium => {
            h = CardHistory {
                due: now + settings.delay(DAY),
                interval_days: 1,
                missed: false,
            }
        }
        Grade::Known if h.due <= now || h.missed => {
            h.interval_days = (h.interval_days * 2).clamp(1, 365);
            h.due = now + settings.delay(h.interval_days * DAY);
            h.missed = false;
        }
        Grade::Known => {}
    }
    tx.execute("INSERT INTO reviews(card_id,due,interval_days,missed) VALUES (?1,?2,?3,?4)
        ON CONFLICT(card_id) DO UPDATE SET due=excluded.due, interval_days=excluded.interval_days, missed=excluded.missed",
        params![id, h.due, h.interval_days, h.missed])?;
    Ok(h)
}

pub async fn grade(id: String, grade: Grade) -> ServerFnResult<CardHistory> {
    grade_at_speed(id, grade, None).await
}

pub async fn grade_at_speed(
    id: String,
    grade: Grade,
    speed: Option<u8>,
) -> ServerFnResult<CardHistory> {
    if !valid_id(&id) {
        return Err(ServerFnError::ServerError {
            message: "Invalid card ID".into(),
            code: 400,
            details: None,
        });
    }
    database(move |tx| record_at_speed(tx, &id, grade, now(), speed)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_reflects_committed_grades() {
        let mut db = Connection::open_in_memory().unwrap();
        let id = "a".repeat(64);
        assert!(transact(&mut db, load).unwrap().is_empty());
        transact(&mut db, |tx| record(tx, &id, Grade::Medium, 100)).unwrap();
        let known = transact(&mut db, |tx| record(tx, &id, Grade::Known, 100 + DAY)).unwrap();
        assert_eq!(known.due, 100 + 3 * DAY);
        assert_eq!(transact(&mut db, load).unwrap()[&id], known);
        let again = transact(&mut db, |tx| record(tx, &id, Grade::Again, 200)).unwrap();
        assert!(again.missed);
        assert_eq!(again.due, 800);
        let medium = transact(&mut db, |tx| record(tx, &id, Grade::Medium, 300)).unwrap();
        assert_eq!(medium.due, 300 + DAY);
        assert!(!medium.missed);
    }

    #[test]
    fn speed_scales_future_waits_and_preserves_ratios() {
        let mut db = Connection::open_in_memory().unwrap();
        let prefs = ReviewSettings {
            group: "esd".into(),
            mode: ReviewMode::Missed,
            show_source: false,
            speed: 3,
        };
        transact(&mut db, |tx| {
            record(tx, "due", Grade::Again, 0)?;
            record(tx, "future", Grade::Medium, 100)?;
            update_settings(tx, &prefs, 700)?;
            update_settings(tx, &prefs, 700)
        })
        .unwrap();
        assert_eq!(transact(&mut db, load_settings).unwrap(), prefs);
        let history = transact(&mut db, load).unwrap();
        assert_eq!(history["due"].due, 600);
        assert_eq!(history["future"].due, 700 + (DAY - 600) / 2);
        for speed in 0..=4 {
            let settings = ReviewSettings {
                speed,
                ..prefs.clone()
            };
            transact(&mut db, |tx| {
                update_settings(tx, &settings, 900)?;
                let retry = record(tx, "a", Grade::Again, 900)?.due - 900;
                let medium = record(tx, "b", Grade::Medium, 900)?.due - 900;
                let known = record(tx, "b", Grade::Known, 900 + medium)?.due - 900 - medium;
                assert_eq!(retry, 2400 >> speed);
                assert_eq!(medium, retry * 144);
                assert_eq!(known, medium * 2);
                Ok(())
            })
            .unwrap();
        }
    }
}
