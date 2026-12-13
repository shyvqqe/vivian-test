//! Reminders, focus sessions and top.gg vote rewards.

use super::Store;
use anyhow::Result;

#[derive(Clone, Debug)]
pub struct Reminder {
    pub id: i64,
    pub guild_id: u64,
    pub channel_id: u64,
    pub user_id: u64,
    pub text: String,
    pub due_at: i64,
    pub kind: String,
}

type ReminderRow = (i64, String, String, String, String, i64, String);

fn reminder_from_row(row: ReminderRow) -> Option<Reminder> {
    Some(Reminder {
        id: row.0,
        guild_id: row.1.parse().ok()?,
        channel_id: row.2.parse().ok()?,
        user_id: row.3.parse().ok()?,
        text: row.4,
        due_at: row.5,
        kind: row.6,
    })
}

impl Store {
    pub async fn add_reminder(
        &self,
        guild_id: u64,
        channel_id: u64,
        user_id: u64,
        text: &str,
        due_at: i64,
        kind: &str,
    ) -> Result<i64> {
        let result = sqlx::query(
            "INSERT INTO reminders(guild_id,channel_id,user_id,text,due_at,kind) VALUES(?,?,?,?,?,?)",
        )
        .bind(guild_id.to_string())
        .bind(channel_id.to_string())
        .bind(user_id.to_string())
        .bind(text)
        .bind(due_at)
        .bind(kind)
        .execute(&self.pool)
        .await?;
        Ok(result.last_insert_rowid())
    }

    pub async fn pending_reminder_count(&self, user_id: u64) -> Result<i64> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM reminders WHERE user_id=? AND delivered=0 AND kind='remind'",
        )
        .bind(user_id.to_string())
        .fetch_one(&self.pool)
        .await?;
        Ok(count)
    }

    pub async fn active_focus(&self, guild_id: u64, user_id: u64) -> Result<Option<i64>> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT due_at FROM reminders WHERE guild_id=? AND user_id=? AND kind='focus' AND delivered=0",
        )
        .bind(guild_id.to_string())
        .bind(user_id.to_string())
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| r.0))
    }

    /// Atomically claim up to `limit` due reminders so each is delivered exactly once.
    pub async fn take_due_reminders(&self, now: i64, limit: i64) -> Result<Vec<Reminder>> {
        let mut tx = self.pool.begin().await?;
        let rows: Vec<ReminderRow> = sqlx::query_as(
            "SELECT id,guild_id,channel_id,user_id,text,due_at,kind FROM reminders WHERE delivered=0 AND due_at<=? ORDER BY due_at LIMIT ?",
        )
        .bind(now)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await?;
        for row in &rows {
            sqlx::query("UPDATE reminders SET delivered=1 WHERE id=?")
                .bind(row.0)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(rows.into_iter().filter_map(reminder_from_row).collect())
    }

    pub async fn user_reminders(&self, user_id: u64) -> Result<Vec<Reminder>> {
        let rows: Vec<ReminderRow> = sqlx::query_as(
            "SELECT id,guild_id,channel_id,user_id,text,due_at,kind FROM reminders WHERE user_id=? AND delivered=0 AND kind='remind' ORDER BY due_at LIMIT 25",
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter_map(reminder_from_row).collect())
    }

    pub async fn cancel_reminder(&self, user_id: u64, id: i64) -> Result<bool> {
        let result = sqlx::query(
            "UPDATE reminders SET delivered=1 WHERE id=? AND user_id=? AND delivered=0",
        )
        .bind(id)
        .bind(user_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn cancel_focus(&self, guild_id: u64, user_id: u64) -> Result<bool> {
        let result = sqlx::query(
            "UPDATE reminders SET delivered=1 WHERE guild_id=? AND user_id=? AND kind='focus' AND delivered=0",
        )
        .bind(guild_id.to_string())
        .bind(user_id.to_string())
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Coins for a finished focus session, capped per day so it cannot be farmed.
    pub async fn reward_focus(&self, guild_id: u64, user_id: u64, coins: i64) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("INSERT OR IGNORE INTO economy_daily_earnings(guild_id,user_id,day,amount) VALUES(?,?,'focus:'||date('now'),0)")
            .bind(guild_id.to_string())
            .bind(user_id.to_string())
            .execute(&mut *tx)
            .await?;
        let (earned,): (i64,) = sqlx::query_as(
            "SELECT amount FROM economy_daily_earnings WHERE guild_id=? AND user_id=? AND day='focus:'||date('now')",
        )
        .bind(guild_id.to_string())
        .bind(user_id.to_string())
        .fetch_one(&mut *tx)
        .await?;
        let granted = coins.min(200 - earned).max(0);
        if granted > 0 {
            sqlx::query("UPDATE economy_daily_earnings SET amount=amount+? WHERE guild_id=? AND user_id=? AND day='focus:'||date('now')")
                .bind(granted)
                .bind(guild_id.to_string())
                .bind(user_id.to_string())
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO economy(guild_id,user_id,coins) VALUES(?,?,?) ON CONFLICT(guild_id,user_id) DO UPDATE SET coins=coins+excluded.coins")
                .bind(guild_id.to_string())
                .bind(user_id.to_string())
                .bind(granted)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(granted)
    }

    pub async fn record_vote(&self, user_id: u64, voted_at: i64, weekend: bool) -> Result<()> {
        sqlx::query("INSERT INTO topgg_votes(user_id,voted_at,weekend) VALUES(?,?,?)")
            .bind(user_id.to_string())
            .bind(voted_at)
            .bind(weekend as i64)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn last_vote(&self, user_id: u64) -> Result<Option<i64>> {
        let row: (Option<i64>,) =
            sqlx::query_as("SELECT max(voted_at) FROM topgg_votes WHERE user_id=?")
                .bind(user_id.to_string())
                .fetch_one(&self.pool)
                .await?;
        Ok(row.0)
    }

    /// Claim one unclaimed vote and credit `coins` in `guild_id`. Returns the number
    /// of votes that were claimed (0 when there is nothing to claim).
    pub async fn claim_votes(&self, guild_id: u64, user_id: u64, coins_per_vote: i64) -> Result<i64> {
        let mut tx = self.pool.begin().await?;
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT id,weekend FROM topgg_votes WHERE user_id=? AND claimed=0 ORDER BY id LIMIT 10",
        )
        .bind(user_id.to_string())
        .fetch_all(&mut *tx)
        .await?;
        if rows.is_empty() {
            tx.rollback().await?;
            return Ok(0);
        }
        let mut total = 0;
        for (id, weekend) in &rows {
            sqlx::query("UPDATE topgg_votes SET claimed=1 WHERE id=?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            total += coins_per_vote * if *weekend != 0 { 2 } else { 1 };
        }
        sqlx::query("INSERT INTO economy(guild_id,user_id,coins) VALUES(?,?,?) ON CONFLICT(guild_id,user_id) DO UPDATE SET coins=coins+excluded.coins")
            .bind(guild_id.to_string())
            .bind(user_id.to_string())
            .bind(total)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(total)
    }

    /// Delete everything Vivian stores about a user (privacy request).
    pub async fn erase_user_data(&self, user_id: u64) -> Result<u64> {
        let user = user_id.to_string();
        let mut removed = 0;
        let mut tx = self.pool.begin().await?;
        for statement in [
            "DELETE FROM ai_history WHERE user_id=?",
            "DELETE FROM ai_preferences WHERE user_id=?",
            "DELETE FROM reminders WHERE user_id=?",
            "DELETE FROM topgg_votes WHERE user_id=?",
            "DELETE FROM profile_status WHERE user_id=?",
            "DELETE FROM public_profiles WHERE user_id=?",
            "DELETE FROM birthdays WHERE user_id=?",
            "DELETE FROM music_playlists WHERE owner_id=?",
            "DELETE FROM wall_likes WHERE user_id=?",
            "DELETE FROM wall_comments WHERE author_id=?",
            "DELETE FROM wall_posts WHERE owner_id=? OR author_id=?",
            "DELETE FROM wall_settings WHERE user_id=?",
            "DELETE FROM crush_choices WHERE user_id=? OR target_id=?",
            "DELETE FROM friends WHERE user_id=? OR friend_id=?",
            "DELETE FROM relationships WHERE user_id=? OR partner_id=?",
            "DELETE FROM relationship_requests WHERE requester_id=? OR target_id=?",
            "DELETE FROM pokes WHERE sender_id=? OR target_id=?",
            "DELETE FROM inventory WHERE user_id=?",
            "DELETE FROM member_progress WHERE user_id=?",
            "DELETE FROM economy_daily_earnings WHERE user_id=?",
            "DELETE FROM economy WHERE user_id=?",
        ] {
            let mut query = sqlx::query(statement).bind(&user);
            if statement.matches('?').count() == 2 {
                query = query.bind(&user);
            }
            removed += query.execute(&mut *tx).await?.rows_affected();
        }
        tx.commit().await?;
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn store() -> Store {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let store = Store { pool };
        store.migrate().await.unwrap();
        store
    }

    #[tokio::test]
    async fn reminders_are_delivered_once_and_cancellable() {
        let store = store().await;
        let id = store.add_reminder(1, 2, 3, "pay rent", 100, "remind").await.unwrap();
        assert_eq!(store.pending_reminder_count(3).await.unwrap(), 1);
        assert!(store.take_due_reminders(50, 10).await.unwrap().is_empty());
        let due = store.take_due_reminders(100, 10).await.unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].text, "pay rent");
        assert!(store.take_due_reminders(200, 10).await.unwrap().is_empty());
        let second = store.add_reminder(1, 2, 3, "later", 500, "remind").await.unwrap();
        assert!(second != id);
        assert!(!store.cancel_reminder(99, second).await.unwrap());
        assert!(store.cancel_reminder(3, second).await.unwrap());
    }

    #[tokio::test]
    async fn focus_reward_is_capped_per_day_and_votes_are_claimed_once() {
        let store = store().await;
        assert_eq!(store.reward_focus(1, 3, 150).await.unwrap(), 150);
        assert_eq!(store.reward_focus(1, 3, 150).await.unwrap(), 50);
        assert_eq!(store.reward_focus(1, 3, 150).await.unwrap(), 0);

        assert_eq!(store.last_vote(7).await.unwrap(), None);
        store.record_vote(7, 1000, false).await.unwrap();
        store.record_vote(7, 2000, true).await.unwrap();
        assert_eq!(store.last_vote(7).await.unwrap(), Some(2000));
        assert_eq!(store.claim_votes(1, 7, 100).await.unwrap(), 300);
        assert_eq!(store.claim_votes(1, 7, 100).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn erase_removes_user_rows() {
        let store = store().await;
        store.add_reminder(1, 2, 3, "x", 100, "remind").await.unwrap();
        store.record_vote(3, 1, false).await.unwrap();
        store.erase_user_data(3).await.unwrap();
        assert_eq!(store.pending_reminder_count(3).await.unwrap(), 0);
        assert_eq!(store.last_vote(3).await.unwrap(), None);
    }
}
