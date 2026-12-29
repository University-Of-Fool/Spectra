use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use sqlx::{Pool, Sqlite, sqlite::SqlitePoolOptions};
use std::path::PathBuf;
use time::{Duration, PlainDateTime};
use tracing::{debug, instrument};
use uuid::Uuid;

use crate::types::*;

// 数据库访问器
#[derive(Clone)]
pub struct DatabaseAccessor {
    pub pool: Pool<Sqlite>,
}

impl std::fmt::Debug for DatabaseAccessor {
    // 输出固定字符串
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "A.N.D.A.") // A Normal Database Accessor
    }
}

impl DatabaseAccessor {
    pub async fn new(db_url: &str) -> Result<Self> {
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect(db_url)
            .await
            .context("Failed to connect to database")?;

        // 执行sqlx迁移
        sqlx::migrate!("../migrations").run(&pool).await?;

        debug!("Successfully initialized database pool at: {}", db_url);

        Ok(Self { pool })
    }

    pub async fn get_sys_config(&self, key: &str) -> anyhow::Result<Option<String>> {
        let result = sqlx::query_scalar!(r#"SELECT value FROM sys_config WHERE key = $1"#, key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(result)
    }

    pub async fn set_sys_config(&self, key: &str, value: &str) -> anyhow::Result<()> {
        sqlx::query!(
            r#"INSERT INTO sys_config (key, value) VALUES ($1, $2) ON CONFLICT(key) DO UPDATE SET value = $2"#,
            key, value
        ).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn create_user(
        &self,
        id: &str,
        name: &str,
        email: &str,
        password: &str,
        descriptor: i64,
        avatar: Option<String>,
    ) -> Result<User> {
        let now = crate::util::local_now();
        let password = format!("{:x}", Sha256::digest(password.as_bytes()));
        let user = sqlx::query_as_unchecked!(
            User,
            r#"
            INSERT INTO users (id, name, email, password, created_at, descriptor, avatar)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING *
            "#,
            id,
            name,
            email,
            password,
            now,
            descriptor,
            avatar
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(user)
    }

    pub async fn admin_user_exists(&self) -> Result<bool> {
        let user = sqlx::query_as_unchecked!(
            User,
            r#"
            SELECT * FROM users
            WHERE id = $1
            "#,
            "00000000-0000-0000-0000-000000000000"
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(user.is_some())
    }
    pub async fn change_user_password(&self, id: &str, password: &str) -> Result<User> {
        let user = sqlx::query_as_unchecked!(
            User,
            r#"
            UPDATE users
            SET password = $1
            WHERE id = $2
            RETURNING *
            "#,
            password,
            id
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(user)
    }

    pub async fn update_user_info(
        &self,
        id: &str,
        name: &str,
        email: &str,
        avatar: Option<String>,
        password: &str,
    ) -> Result<User> {
        let user = sqlx::query_as_unchecked!(
            User,
            r#"
            UPDATE users
            SET name = $1, email = $2, avatar = $3, password = $4
            WHERE id = $5
            RETURNING *
            "#,
            name,
            email,
            avatar,
            password,
            id
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(user)
    }

    pub async fn get_user_by_id(&self, id: &str) -> Result<Option<User>> {
        let user = sqlx::query_as_unchecked!(
            User,
            r#"
            SELECT * FROM users
            WHERE id = $1
            "#,
            id
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(user)
    }

    pub async fn get_user_by_email(&self, email: &str) -> Result<Option<User>> {
        let user = sqlx::query_as_unchecked!(
            User,
            r#"
            SELECT * FROM users
            WHERE email = $1
            "#,
            email
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(user)
    }

    pub async fn get_all_users(&self) -> Result<Vec<User>> {
        let users = sqlx::query_as_unchecked!(
            User,
            r#"
            SELECT * FROM users
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(users)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_item(
        &self,
        short_path: &str,
        item_type: ItemType,
        data: &str,
        expires_at: Option<PlainDateTime>,
        max_visits: Option<i64>,
        password_hash: Option<&str>,
        extra_data: Option<&str>,
        creator: Option<&str>,
    ) -> anyhow::Result<Item> {
        // 因为 Spectra 不是分布式的，使用 UUID v7 是一个十分经济、完全保证唯一并且有序的选择
        let id = Uuid::now_v7().to_string();
        let now = crate::util::local_now();

        let item = sqlx::query_as_unchecked!(
            Item,
            r#"
            INSERT INTO items (id, short_path, item_type, data, expires_at, max_visits, visits, password_hash, created_at, extra_data, creator, available)
            VALUES ($1, $2, $3, $4, $5, $6, 0, $7, $8, $9, $10, $11)
            RETURNING *
            "#,
            id,
            short_path,
            item_type,
            data,
            expires_at,
            max_visits,
            password_hash,
            now,
            extra_data,
            creator,
            true,
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(item)
    }

    pub async fn get_item(&self, short_path: &str) -> anyhow::Result<Option<Item>> {
        let item = sqlx::query_as_unchecked!(
            Item,
            r#"
            SELECT * FROM items
            WHERE short_path = $1
            "#,
            short_path
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(item)
    }

    pub async fn get_user_items(
        &self,
        user_id: &str,
        offset: i64,
        limit: i64,
    ) -> anyhow::Result<Vec<Item>> {
        let items = sqlx::query_as_unchecked!(
            Item,
            r#"
            SELECT * FROM items
            WHERE creator = $1
            ORDER BY created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            user_id,
            limit,
            offset
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(items)
    }

    pub async fn count_user_items(&self, user_id: &str) -> anyhow::Result<i64> {
        let total = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) as "count!: i64" FROM items
            WHERE creator = $1
            "#,
            user_id
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(total)
    }

    pub async fn get_user_img_items(
        &self,
        user_id: &str,
        offset: i64,
        limit: i64,
    ) -> anyhow::Result<Vec<Item>> {
        let items = sqlx::query_as_unchecked!(
            Item,
            r#"
            SELECT * FROM items
            WHERE creator = $1 
            AND EXISTS(
                SELECT 1 FROM file_metadata
                WHERE items.id = file_metadata.item_id
                AND file_metadata.img = TRUE
            )
            ORDER BY created_at DESC
            LIMIT $2 OFFSET $3
            "#,
            user_id,
            limit,
            offset
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(items)
    }

    pub async fn count_user_img_items(&self, user_id: &str) -> anyhow::Result<i64> {
        let total = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) as "count!: i64" FROM items
            WHERE creator = $1 
            AND EXISTS(
                SELECT 1 FROM file_metadata
                WHERE items.id = file_metadata.item_id
                AND file_metadata.img = TRUE
            )
            "#,
            user_id
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(total)
    }

    pub async fn get_all_items(&self, offset: i64, limit: i64) -> anyhow::Result<Vec<Item>> {
        let items = sqlx::query_as_unchecked!(
            Item,
            r#"
            SELECT * FROM items
            ORDER BY created_at DESC
            LIMIT $1 OFFSET $2
            "#,
            limit,
            offset
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(items)
    }

    pub async fn count_all_items(&self) -> anyhow::Result<i64> {
        let total = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) as "count!: i64" FROM items
            "#
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(total)
    }

    pub async fn item_exists(&self, path: &str) -> Result<bool> {
        let item = sqlx::query_as_unchecked!(
            Item,
            r#"
            SELECT * FROM items
            WHERE short_path = $1
            "#,
            path
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(item.is_some())
    }

    pub async fn remove_item(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query!(
            r#"
            DELETE FROM items
            WHERE id = $1
            "#,
            id
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_item_available(&self, id: &str, available: bool) -> anyhow::Result<()> {
        if available {
            sqlx::query!(
                r#"
            UPDATE items
            SET available = $1, should_drop_at = NULL
            WHERE id = $2
            "#,
                available,
                id
            )
            .execute(&self.pool)
            .await?;
        } else {
            let expiration_time = crate::util::local_now() + Duration::days(7);
            sqlx::query!(
                r#"
                UPDATE items
                SET available = $1, should_drop_at = $2
                WHERE id = $3
                "#,
                available,
                expiration_time,
                id
            )
            .execute(&self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn upload_item_file(&self, id: &str, data: &str) -> anyhow::Result<bool> {
        let result =
            sqlx::query("UPDATE items SET data = $1 WHERE id = $2 AND data = 'dummy_file.txt'")
                .bind(data)
                .bind(id)
                .execute(&self.pool)
                .await?;
        Ok(result.rows_affected() > 0)
    }

    pub async fn create_file_item_metadata(
        &self,
        item_id: &str,
        img: bool,
        size: u64,
    ) -> anyhow::Result<()> {
        let size = size as i64;
        sqlx::query!(
            r#"
            INSERT INTO file_metadata (item_id, img, size)
            VALUES ($1, $2, $3)
            "#,
            item_id,
            img,
            size
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn log_access(
        &self,
        item_id: &str,
        path: &str,
        operation: OperationType,
        success: bool,
        ip_address: &str,
        initiator: Option<&str>,
    ) -> anyhow::Result<AccessLog> {
        let id = Uuid::now_v7().to_string();
        let now = crate::util::local_now();
        let log = sqlx::query_as_unchecked!(
            AccessLog,
            r#"
            INSERT INTO access_logs (id, item_id, accessed_at, path, operation, success, ip_address, initiator)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING *
            "#,
            id,
            item_id,
            now,
            path,
            operation,
            success,
            ip_address,
            initiator
        )
        .fetch_one(&self.pool)
        .await?;
        if success {
            sqlx::query!(
                r#"
            UPDATE items
            SET visits = visits + 1
            WHERE id = $1
            "#,
                item_id
            )
            .execute(&self.pool)
            .await?;
        }
        Ok(log)
    }

    pub async fn get_item_access_logs(&self, short_path: &str) -> anyhow::Result<Vec<AccessLog>> {
        let logs = sqlx::query_as_unchecked!(
            AccessLog,
            r#"
            SELECT al.*
            FROM access_logs al
            JOIN items i ON al.item_id = i.id
            WHERE i.short_path = $1
            ORDER BY al.accessed_at DESC
            "#,
            short_path
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(logs)
    }

    pub async fn remove_user(&self, user_id: &str) -> anyhow::Result<()> {
        sqlx::query!(
            r#"
            DELETE FROM users
            WHERE id = $1
            "#,
            user_id
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    #[instrument(skip(self, fa))]
    pub async fn refresh_db(&self, fa: FileAccessor) -> anyhow::Result<()> {
        tracing::info!("Refreshing database...");
        let mut transaction = self.pool.begin().await?;
        let now = crate::util::local_now();
        // 标记失效的项目
        sqlx::query!(
            r#"
            UPDATE items
            SET
              available = 0,
              should_drop_at = datetime(?, '+7 days')
            WHERE
              available = 1 AND (
                expires_at <= datetime(?)
                OR (max_visits IS NOT NULL AND visits >= max_visits)
              )
          "#,
            now,
            now
        )
        .execute(&mut *transaction)
        .await?;

        let result = sqlx::query!(
            r#"
            DELETE FROM items
            WHERE
              available = 0 AND should_drop_at <= datetime(?)
            RETURNING data;
            "#,
            now
        )
        .fetch_all(&mut *transaction)
        .await?;

        transaction.commit().await?;
        for data in result {
            fa.remove_file(&data.data).await?;
        }
        Ok(())
    }

    pub async fn get_pending_version_updates(&self) -> anyhow::Result<Vec<VersionHistory>> {
        let updates = sqlx::query_as!(
            VersionHistory,
            r#"
            SELECT * FROM version_history
            WHERE applied = FALSE
            "#
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(updates)
    }
    pub async fn mark_version_as_applied(&self, version_name: &str) -> anyhow::Result<()> {
        sqlx::query!(
            r#"
            UPDATE version_history
            SET applied = TRUE
            WHERE name = $1
            "#,
            version_name
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct FileAccessor {
    data_dir: PathBuf,
}
impl FileAccessor {
    pub fn new(data_dir: String) -> Self {
        debug!("Successfully initialized file accessor at: {}", &data_dir);
        let path = PathBuf::from(&data_dir).join("dummy_file.txt");
        if !path.exists() {
            debug!("dummy_file.txt not found, creating...");
            // 这里用 std 而不是 tokio 的 fs 模块是因为目前服务器还没有启动，不需要异步执行
            std::fs::write(path, "This file is not uploaded yet, please wait!\n").unwrap();
        }
        Self {
            data_dir: PathBuf::from(data_dir),
        }
    }

    pub async fn get_string(&self, path: String) -> Option<String> {
        let path = self.data_dir.join(path);
        if path.exists() {
            let content = tokio::fs::read_to_string(path).await.unwrap();
            Some(content)
        } else {
            None
        }
    }

    pub async fn get_file(&self, path: String) -> Option<tokio::fs::File> {
        let path = self.data_dir.join(path);
        if path.exists() {
            let file = tokio::fs::File::open(path).await.unwrap();
            Some(file)
        } else {
            None
        }
    }

    pub async fn write_file(&self, path: String, content: &[u8]) -> anyhow::Result<()> {
        let path = self.data_dir.join(path);
        let mut file = tokio::fs::File::create(path).await?;
        tokio::io::AsyncWriteExt::write_all(&mut file, content).await?;
        Ok(())
    }

    pub async fn remove_file(&self, path: &str) -> anyhow::Result<()> {
        let path = self.data_dir.join(path);
        if path.exists() {
            tokio::fs::remove_file(path).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[tokio::test]
    async fn timestamps_round_trip_as_local_naive_text() {
        let db = DatabaseAccessor::new("sqlite::memory:").await.unwrap();
        let before = crate::util::local_now();
        let expires_at = before + Duration::hours(1);
        let user = db
            .create_user("user", "User", "user@example.com", "password", 0, None)
            .await
            .unwrap();
        let item = db
            .create_item(
                "timestamp-test",
                ItemType::Link,
                "https://example.com",
                Some(expires_at),
                None,
                None,
                None,
                Some(&user.id),
            )
            .await
            .unwrap();
        let after = crate::util::local_now();

        assert!(user.created_at >= before && user.created_at <= after);
        assert!(item.created_at >= before && item.created_at <= after);
        assert_eq!(item.expires_at, Some(expires_at));

        let raw_created_at: String =
            sqlx::query_scalar("SELECT created_at FROM users WHERE id = $1")
                .bind(&user.id)
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert!(!raw_created_at.contains('T'));
        assert!(!raw_created_at.contains('Z'));
        assert!(!raw_created_at.contains('+'));

        let stored = db.get_item("timestamp-test").await.unwrap().unwrap();
        assert_eq!(stored.created_at, item.created_at);
        assert_eq!(stored.expires_at, Some(expires_at));

        let log = db
            .log_access(
                &item.id,
                "/timestamp-test",
                OperationType::Get,
                true,
                "127.0.0.1",
                None,
            )
            .await
            .unwrap();
        let after_log = crate::util::local_now();
        assert!(log.accessed_at >= before && log.accessed_at <= after_log);
        let logs = db.get_item_access_logs("timestamp-test").await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].accessed_at, log.accessed_at);
    }

    #[tokio::test]
    async fn encoded_access_paths_increment_the_matching_item() {
        let db = DatabaseAccessor::new("sqlite::memory:").await.unwrap();
        let item = db
            .create_item(
                "文件 a/b",
                ItemType::Link,
                "https://example.com",
                None,
                None,
                None,
                None,
                None,
            )
            .await
            .unwrap();
        let encoded_path = "/%E6%96%87%E4%BB%B6%20a%2Fb";

        db.log_access(
            &item.id,
            encoded_path,
            OperationType::Get,
            true,
            "127.0.0.1",
            None,
        )
        .await
        .unwrap();

        let updated = db.get_item("文件 a/b").await.unwrap().unwrap();
        assert_eq!(updated.visits, 1);
        let logs = db.get_item_access_logs("文件 a/b").await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].path, encoded_path);
    }

    #[tokio::test]
    async fn decodes_existing_chrono_local_timestamps() {
        let db = DatabaseAccessor::new("sqlite::memory:").await.unwrap();
        sqlx::query(
            r#"
            INSERT INTO items (id, short_path, item_type, data, created_at, available)
            VALUES ($1, $2, 'link', 'https://example.com', $3, TRUE)
            "#,
        )
        .bind("legacy-item")
        .bind("legacy")
        .bind("2024-01-02 03:04:05.123456789")
        .execute(&db.pool)
        .await
        .unwrap();

        let item = db.get_item("legacy").await.unwrap().unwrap();
        assert_eq!(item.created_at, datetime!(2024-01-02 03:04:05.123456789));
    }
}
