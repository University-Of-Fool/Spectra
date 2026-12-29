use crate::data::FileAccessor;
use crate::types::{Item, ItemType, User, UserPermission};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Serialize)]
pub struct ItemSimplified {
    pub id: String,
    pub short_path: String,
    pub item_type: ItemType,
    pub visits: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub creator: Option<String>,
    pub available: bool,
}

impl From<Item> for ItemSimplified {
    fn from(item: Item) -> Self {
        Self {
            id: item.id,
            short_path: item.short_path,
            item_type: item.item_type,
            visits: item.visits,
            created_at: crate::util::local_to_utc(item.created_at),
            creator: item.creator,
            available: item.available,
        }
    }
}

#[derive(Serialize)]
pub struct ApiUser {
    pub id: String,
    pub name: String,
    pub email: String,
    pub avatar: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub descriptor: Vec<UserPermission>,
    pub item_count: i64,
}

impl ApiUser {
    pub async fn from_user(user: User, db: &crate::data::DatabaseAccessor) -> anyhow::Result<Self> {
        let item_count = db.count_user_items(&user.id).await?;
        Ok(Self {
            id: user.id,
            name: user.name,
            email: user.email,
            avatar: user.avatar,
            created_at: crate::util::local_to_utc(user.created_at),
            descriptor: UserPermission::from_i64(user.descriptor),
            item_count,
        })
    }
}

#[derive(Deserialize)]
pub struct ApiUserCreate {
    pub name: String,
    pub email: String,
    pub password: String,
    pub descriptor: Vec<UserPermission>,
    pub avatar: Option<String>,
}

#[derive(Serialize)]
pub struct ApiCode {
    pub id: String,
    pub path: String,
    pub content: String,
    pub language: Option<String>,
}

impl ApiCode {
    pub async fn read_from(item: Item, fa: FileAccessor) -> Self {
        let content = fa
            .get_string(item.data)
            .await
            .unwrap_or("null".to_string());
        Self {
            id: item.id,
            path: item.short_path,
            content,
            language: item.extra_data,
        }
    }
}

#[derive(Deserialize, Debug)]
pub struct ApiItemUpload {
    pub data: String,
    pub expires_at: Option<String>,
    pub extra_data: Option<String>,
    pub item_type: ItemType,
    pub max_visits: Option<i64>,
    pub password: Option<String>,
}

#[derive(Serialize)]
pub struct ApiItemFull {
    pub id: String,
    pub short_path: String,
    pub item_type: ItemType,
    pub data: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    pub max_visits: Option<i64>,
    pub visits: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub extra_data: Option<String>,
    pub creator: Option<String>,
    pub available: bool,
}

impl From<Item> for ApiItemFull {
    fn from(item: Item) -> Self {
        Self {
            id: item.id,
            short_path: item.short_path,
            item_type: item.item_type,
            data: item.data,
            expires_at: item.expires_at.map(crate::util::local_to_utc),
            max_visits: item.max_visits,
            visits: item.visits,
            created_at: crate::util::local_to_utc(item.created_at),
            extra_data: item.extra_data,
            creator: item.creator,
            available: item.available,
        }
    }
}

#[derive(Serialize)]
pub struct ApiList<T> {
    pub total: i64,
    pub items: Vec<T>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn api_timestamps_remain_utc_rfc3339() {
        let item = Item {
            id: "id".to_string(),
            short_path: "path".to_string(),
            item_type: ItemType::Link,
            data: "https://example.com".to_string(),
            expires_at: Some(datetime!(2024-01-15 12:00:00)),
            max_visits: None,
            visits: 0,
            password_hash: None,
            created_at: datetime!(2024-01-15 11:00:00),
            extra_data: None,
            creator: None,
            available: true,
            should_drop_at: None,
        };
        let json = serde_json::to_value(ApiItemFull::from(item)).unwrap();
        for field in ["created_at", "expires_at"] {
            let timestamp = json[field].as_str().unwrap();
            assert!(timestamp.ends_with('Z'));
            assert!(timestamp.contains('T'));
            OffsetDateTime::parse(timestamp, &time::format_description::well_known::Rfc3339)
                .unwrap();
        }
    }
}
