use crate::data::DatabaseAccessor;
use crate::types::AppState;
use axum::body::Body;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::IntoResponse;
use axum::{
    extract::{Request, State},
    middleware::Next,
    response::Response,
};
use futures_util::stream::StreamExt;
use http_body_util::BodyExt;
use percent_encoding::NON_ALPHANUMERIC;
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::net::SocketAddr;
use std::time::SystemTime;
use time::{OffsetDateTime, PlainDateTime};
use tokio::io::AsyncSeekExt;
use tokio_util::io::ReaderStream;
use tracing::{debug, error, info, instrument};

fn last_n_characters(source: &str, n: usize) -> String {
    source
        .chars()
        .rev()
        .take(n)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn decode_request_path(path: &str) -> Result<Cow<'_, str>, std::str::Utf8Error> {
    percent_decode_str(path.trim_start_matches('/')).decode_utf8()
}

fn item_etag(kind: &str, short_path: &str, id: &str) -> String {
    format!(
        "\"spectra-{kind}:{}:{}\"",
        percent_encoding::utf8_percent_encode(short_path, NON_ALPHANUMERIC),
        last_n_characters(id, 10)
    )
}

fn etag_matches(values: &str, etag: &str) -> bool {
    values.split(',').any(|value| {
        let value = value.trim();
        value == "*"
            || value.strip_prefix("W/").unwrap_or(value) == etag.strip_prefix("W/").unwrap_or(etag)
    })
}

fn matching_if_none_match(headers: &HeaderMap, etag: &str) -> Option<bool> {
    headers.get(header::IF_NONE_MATCH).map(|value| {
        value
            .to_str()
            .is_ok_and(|values| etag_matches(values, etag))
    })
}

fn not_modified(etag: &str, cache_control: HeaderValue) -> Response {
    (
        StatusCode::NOT_MODIFIED,
        [
            (header::ETAG, HeaderValue::from_str(etag).unwrap()),
            (header::CACHE_CONTROL, cache_control),
        ],
    )
        .into_response()
}

fn file_cache_control(item: &crate::types::Item, now: PlainDateTime) -> HeaderValue {
    if item.password_hash.is_some() || item.max_visits.is_some() {
        return HeaderValue::from_static("private, no-cache");
    }
    let max_age = item.expires_at.map_or(31_536_000, |expire| {
        (crate::util::local_to_utc(expire) - crate::util::local_to_utc(now))
            .whole_seconds()
            .max(0)
    });
    HeaderValue::from_str(&format!("public, max-age={max_age}")).unwrap()
}

fn file_response_builder(
    item: &crate::types::Item,
    data: &str,
    now: PlainDateTime,
    last_modified: SystemTime,
) -> http::response::Builder {
    Response::builder()
        .header(
            header::CONTENT_DISPOSITION,
            if let Some(filename) = &item.extra_data {
                format!("attachment; filename=\"{filename}\"")
            } else {
                "inline".to_string()
            },
        )
        .header(header::ACCEPT_RANGES, "bytes")
        .header(
            header::CONTENT_TYPE,
            mime_guess::from_path(data)
                .first_or(mime_guess::mime::APPLICATION_OCTET_STREAM)
                .to_string(),
        )
        .header(header::CACHE_CONTROL, file_cache_control(item, now))
        .header(
            header::LAST_MODIFIED,
            httpdate::fmt_http_date(last_modified),
        )
        .header(header::ETAG, item_etag("file", &item.short_path, &item.id))
}

fn http_date_time(date: OffsetDateTime) -> SystemTime {
    SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(date.unix_timestamp().max(0) as u64)
}

fn if_range_matches(value: &str, etag: &str, last_modified: SystemTime) -> bool {
    if value.starts_with('"') || value.starts_with("W/") {
        !etag.starts_with("W/") && value == etag
    } else {
        httpdate::parse_http_date(value).is_ok_and(|date| date == last_modified)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ByteRange {
    start: u64,
    end: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum RangeError {
    Invalid,
    Unsatisfiable,
}

fn parse_byte_range(value: &str, size: u64) -> Result<ByteRange, RangeError> {
    let value = value.strip_prefix("bytes=").ok_or(RangeError::Invalid)?;
    if value.contains(',') {
        return Err(RangeError::Invalid);
    }
    let (start, end) = value.split_once('-').ok_or(RangeError::Invalid)?;
    if start.is_empty() {
        let suffix = end.parse::<u64>().map_err(|_| RangeError::Invalid)?;
        if suffix == 0 || size == 0 {
            return Err(RangeError::Unsatisfiable);
        }
        return Ok(ByteRange {
            start: size.saturating_sub(suffix),
            end: size - 1,
        });
    }
    let start = start.parse::<u64>().map_err(|_| RangeError::Invalid)?;
    let end = if end.is_empty() {
        size.saturating_sub(1)
    } else {
        end.parse::<u64>().map_err(|_| RangeError::Invalid)?
    };
    if size == 0 || start >= size || end < start {
        return Err(RangeError::Unsatisfiable);
    }
    Ok(ByteRange {
        start,
        end: end.min(size - 1),
    })
}

async fn to_frontend(
    next: Next,
    frontend_path: &str,
    replace_pattern: Option<(&str, String)>,
    etag: Option<String>,
) -> Response {
    let next_req = Request::builder()
        .method("GET")
        .uri(frontend_path)
        .body(Body::empty())
        .unwrap();
    let mut resp = next.run(next_req).await;
    if let Some(ptn) = replace_pattern {
        let (mut parts, body) = resp.into_parts();
        let collected_body = body.collect();
        let new_body = String::from_utf8_lossy(&collected_body.await.unwrap().to_bytes())
            .replace(ptn.0, &ptn.1);
        parts.headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-cache"),
        );
        if let Some(etag) = etag {
            parts
                .headers
                .insert(header::ETAG, HeaderValue::from_str(&etag).unwrap());
        } else {
            parts.headers.remove(header::ETAG);
        }
        resp = (parts, new_body).into_response();
    }
    resp
}

async fn resp_404(next: Next) -> Response {
    let mut resp = next
        .run(
            Request::builder()
                .method("GET")
                .uri("/not_found/index.html")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    *resp.status_mut() = StatusCode::NOT_FOUND;
    resp
}

async fn log_access(
    da: DatabaseAccessor,
    item_id: String,
    (parts, body): (Parts, Body),
    success: bool,
) -> Request<Body> {
    let db_res = da
        .log_access(
            &item_id,
            parts.uri.path(),
            crate::types::OperationType::Get,
            success,
            &parts
                .extensions
                .get::<SocketAddr>()
                .cloned()
                .map_or("unknown".to_string(), |addr| addr.ip().to_string()),
            None,
        )
        .await;
    let request = Request::from_parts(parts, body);
    if db_res.is_err() {
        error!("Failed to log access: {:?}", db_res.err());
    }
    request
}

#[async_recursion::async_recursion]
#[instrument(skip(state, request, next))]
pub async fn main_service(
    State(state): State<AppState>,
    request: Request<Body>,
    next: Next,
) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET, HEAD")],
        )
            .into_response();
    }

    let path = match decode_request_path(request.uri().path()) {
        Ok(path) => path,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                "request path is not valid percent-encoded UTF-8",
            )
                .into_response();
        }
    };

    // 如果站点未正确安装，拦截所有非 /setup/ 的请求
    if !state.runtime_config.load().setup {
        let redirect_to_setup = (
            StatusCode::FOUND,
            [(header::LOCATION, "/setup/".to_string())],
        )
            .into_response();

        // 如果请求的路径是以下路径之一，则直接返回 302 to /setup/
        // 在末尾加一个 /：以避免有些时候访问路径末尾不带 / 导致匹配失败（比如访问 /dashboard 而不是 /dashboard/）
        // 同时避免像是 /dashboard-something 这样的路径被误判为访问了 /dashboard/
        static PAGES: [&str; 5] = ["dashboard/", "code/", "password/", "not_found/", "admin/"];
        let path = format!("{}/", path.trim_start_matches('/'));
        if path == "/" || PAGES.iter().find(|&&p| path.starts_with(p)).is_some() {
            return redirect_to_setup;
        }

        // 不拦截正常前端资源
        let resp = next.run(request).await;
        if resp.status() == StatusCode::NOT_FOUND {
            return redirect_to_setup;
        }
        return resp;
    } else {
        if path.starts_with("setup") {
            return (StatusCode::FOUND, [(header::LOCATION, "/".to_string())]).into_response();
        }
    }

    let item = state.database_accessor.get_item(&path).await.unwrap();
    if item.is_none() {
        debug!("Request to {} routed to frontend", request.uri().path());

        let raw_path = request.uri().path().trim_start_matches('/');

        #[cfg(not(debug_assertions))]
        {
            let path = path.as_ref();
            // 防止直接访问一些不应该直接访问的前端路由
            let forbidden_paths = ["code", "dashboard", "not_found", "password"];
            let path_segment = path.split('/').next().unwrap_or(""); //
            if forbidden_paths.contains(&path_segment) {
                return resp_404(next).await;
            }
        }

        if raw_path.is_empty() {
            if !cfg!(debug_assertions) {
                // 对于生产环境直接转写请求到 /dashboard/
                let (mut parts, body) = request.into_parts();
                parts.uri = axum::http::uri::Uri::builder()
                    .path_and_query("/dashboard/index.html")
                    .build()
                    .unwrap();
                return next.run(Request::from_parts(parts, body)).await;
            }
            // 开发环境保留路径（因为如果直接转写会导致 Vite 无法解析路径）
            return (
                StatusCode::FOUND,
                [(header::LOCATION, "/dashboard/".to_string())],
            )
                .into_response();
        }

        // 既不是 API，也在数据库里不存在，于是将项目路由给前端
        return next.run(request).await;
    }
    let item = item.unwrap();
    let now = crate::util::local_now();
    let now_utc = crate::util::local_to_utc(now);
    debug!("Item {} queried from the database: {:?}", item.id, item);
    let item_id_clone = item.id.clone();
    let da_clone = state.database_accessor.clone();
    // 检查项目是否过期
    if item
        .expires_at
        .is_some_and(|t| crate::util::local_to_utc(t) < now_utc)
        || item.max_visits.is_some_and(|v| item.visits >= v)
    {
        let item_id = item.id.clone();
        info!("Item {} is expired. Marking as unavailable...", item_id);
        let _ = state
            .database_accessor
            .update_item_available(&item_id, false)
            .await;
        return resp_404(next).await;
    }
    // 尝试获取项目的创建者信息
    let (username, avatar_url) = if let Some(creator) = &item.creator
        && !creator.starts_with("guest")
    {
        if let Ok(Some(user)) = state.database_accessor.get_user_by_id(creator).await {
            (user.name, user.avatar)
        } else {
            ("Guest".to_string(), None)
        }
    } else {
        ("Guest".to_string(), None)
    };

    // 将下面被解析参数消耗了的 request 恢复
    let request = if let Some(password) = item.password_hash.clone() {
        #[derive(Deserialize)]
        struct PasswordForm {
            password: Option<String>,
        }

        // 使用 from_request_parts 提取密码
        let (mut parts, body) = request.into_parts();
        let query = axum::extract::Query::<PasswordForm>::from_request_parts(&mut parts, &()).await;
        if let Ok(form) = query {
            let input_password = form.0.password;
            if let Some(pswd) = input_password {
                if format!("{:x}", Sha256::digest(pswd)) != password {
                    // 密码已提供但不正确
                    debug!("Incorrect password provided for item {}", item.id,);
                    log_access(da_clone, item_id_clone, (parts, body), false).await;
                    return to_frontend(
                        next,
                        "/password/",
                        Some((
                            "\"{{{#JSON#}}}\"",
                            serde_json::to_string(&crate::types::PasswordInformation {
                                error: true,
                                path_name: item.short_path,
                                creator_name: username,
                                creator_avatar: avatar_url,
                            })
                            .unwrap_or("{}".to_string()),
                        )),
                        None,
                    )
                    .await;
                }
            } else {
                // 密码未提供
                debug!("No password provided for a protected item {}", item.id);

                return to_frontend(
                    next,
                    "/password/",
                    Some((
                        "\"{{{#JSON#}}}\"",
                        serde_json::to_string(&crate::types::PasswordInformation {
                            error: false,
                            path_name: item.short_path,
                            creator_name: username,
                            creator_avatar: avatar_url,
                        })
                        .unwrap_or("{}".to_string()),
                    )),
                    None,
                )
                .await;
            }
        }
        // 如果密码正确则进入下一步
        debug!("Password authentication passed for {}", item.id);
        Request::from_parts(parts, body)
    } else {
        request
    };
    let request = log_access(da_clone, item_id_clone, request.into_parts(), true).await;
    debug!("Incoming request to {} {}", item.item_type, item.id);
    match item.item_type {
        crate::types::ItemType::Link => Response::builder()
            .status(302)
            .header("Location", item.data)
            .body(Body::empty())
            .unwrap(),
        crate::types::ItemType::Code => {
            if let Some(code_content) = state.file_accessor.get_string(item.data).await {
                let etag = item_etag("code", &item.short_path, &item.id);
                if matching_if_none_match(request.headers(), &etag) == Some(true) {
                    return not_modified(&etag, HeaderValue::from_static("private, no-cache"));
                }
                to_frontend(
                    next,
                    "/code/",
                    Some((
                        "\"{{{#JSON#}}}\"",
                        serde_json::to_string(&crate::types::CodeInformation {
                            extra_data: item.extra_data.unwrap_or("text".to_string()),
                            content: code_content,
                            creator_name: username,
                            creator_avatar: avatar_url,
                        })
                        .unwrap_or("{}".to_string()),
                    )),
                    Some(etag),
                )
                .await
            } else {
                resp_404(next).await
            }
        }
        crate::types::ItemType::File => {
            if item.data == "dummy_file.txt" {
                return resp_404(next).await;
            }
            let item_data_clone = item.data.clone();
            let etag = item_etag("file", &item.short_path, &item.id);
            let cache_control = file_cache_control(&item, now);
            let last_modified = crate::util::local_to_utc(item.created_at);
            let last_modified_time = http_date_time(last_modified);
            let if_none_match = matching_if_none_match(request.headers(), &etag);
            if if_none_match == Some(true) {
                return not_modified(&etag, cache_control);
            }
            if if_none_match.is_none()
                && let Some(if_modified_since) = request.headers().get(header::IF_MODIFIED_SINCE)
                && let Ok(date) = if_modified_since.to_str()
                && let Ok(date) = httpdate::parse_http_date(date)
                && date >= last_modified_time
            {
                return not_modified(&etag, cache_control);
            }
            let range_applicable = request.headers().get(header::IF_RANGE).is_none_or(|value| {
                value
                    .to_str()
                    .is_ok_and(|value| if_range_matches(value, &etag, last_modified_time))
            });
            if let Some(mut file) = state.file_accessor.get_file(item_data_clone.clone()).await {
                let file_size = file.metadata().await.unwrap().len();
                let range_header = request
                    .headers()
                    .get(header::RANGE)
                    .and_then(|value| value.to_str().ok());
                let range = if range_applicable {
                    match range_header {
                        Some(value) => parse_byte_range(value, file_size).map(Some),
                        None => Ok(None),
                    }
                } else {
                    Ok(None)
                };
                let mut response_builder =
                    file_response_builder(&item, &item_data_clone, now, last_modified_time)
                        .header(header::CONTENT_LENGTH, file_size);

                // 如果 extra_data 为空，允许任何源访问
                if item.extra_data.is_none()
                    && let Some(origin) = request.headers().get("Origin")
                {
                    response_builder =
                        response_builder.header("Access-Control-Allow-Origin", origin.clone());
                }

                match range {
                    Ok(Some(range)) => {
                        let _ = file.seek(std::io::SeekFrom::Start(range.start)).await;
                        let content_length = range.end - range.start + 1;
                        response_builder
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(header::CONTENT_LENGTH, content_length)
                            .header(
                                header::CONTENT_RANGE,
                                format!("bytes {}-{}/{}", range.start, range.end, file_size),
                            )
                            .body(Body::from_stream(
                                ReaderStream::new(file).take(content_length as usize),
                            ))
                            .unwrap()
                    }
                    Ok(None) | Err(RangeError::Invalid) => response_builder
                        .status(StatusCode::OK)
                        .body(Body::from_stream(ReaderStream::new(file)))
                        .unwrap(),
                    Err(RangeError::Unsatisfiable) => response_builder
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header(header::CONTENT_LENGTH, 0)
                        .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                        .body(Body::empty())
                        .unwrap(),
                }
            } else {
                resp_404(next).await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::{Duration, OffsetDateTime};

    fn test_item(path: &str) -> crate::types::Item {
        crate::types::Item {
            id: "12345678-1234-1234-1234-1234567890ab".to_string(),
            short_path: path.to_string(),
            item_type: crate::types::ItemType::File,
            data: "dummy_file.txt".to_string(),
            expires_at: None,
            max_visits: None,
            visits: 0,
            password_hash: None,
            created_at: crate::util::local_now(),
            extra_data: None,
            creator: None,
            available: true,
            should_drop_at: None,
        }
    }

    #[test]
    fn etag_comparison_is_weak_and_supports_lists_and_wildcards() {
        let etag = "\"spectra-file:abc:1234567890\"";
        assert!(etag_matches(&format!("W/{etag}"), etag));
        assert!(etag_matches(etag, &format!("W/{etag}")));
        assert!(etag_matches(&format!("\"other\", W/{etag}"), etag));
        assert!(etag_matches("*", etag));
        assert!(!etag_matches("\"other\"", etag));
    }

    #[test]
    fn item_etag_percent_encodes_non_ascii_paths() {
        let item = test_item("文件");
        let etag = item_etag("file", &item.short_path, &item.id);
        assert!(etag.contains("%E6%96%87%E4%BB%B6"));
        assert!(HeaderValue::from_str(&etag).is_ok());
    }

    #[test]
    fn request_paths_are_percent_decoded_once() {
        assert_eq!(
            decode_request_path("/%E6%96%87%E4%BB%B6%20a%2Fb").unwrap(),
            "文件 a/b"
        );
        assert_eq!(decode_request_path("/a%2520b").unwrap(), "a%20b");
        assert_eq!(decode_request_path("/a+b").unwrap(), "a+b");
        assert!(decode_request_path("/%FF").is_err());
    }

    #[test]
    fn if_range_requires_a_strong_matching_etag() {
        let etag = "\"spectra-file:abc:1234567890\"";
        let now = http_date_time(OffsetDateTime::now_utc());
        assert!(if_range_matches(etag, etag, now));
        assert!(!if_range_matches(&format!("W/{etag}"), etag, now));
        assert!(!if_range_matches(etag, &format!("W/{etag}"), now));
    }

    #[test]
    fn if_range_requires_an_exact_modified_date() {
        let now = http_date_time(OffsetDateTime::now_utc());
        let date = httpdate::fmt_http_date(now);
        assert!(if_range_matches(&date, "\"etag\"", now));
        assert!(!if_range_matches(
            &httpdate::fmt_http_date(now + std::time::Duration::from_secs(1)),
            "\"etag\"",
            now,
        ));
    }

    #[test]
    fn http_dates_use_gmt_and_drop_subsecond_precision() {
        let instant = time::macros::datetime!(2024-01-02 03:04:05.123456789 UTC);
        assert_eq!(
            httpdate::fmt_http_date(http_date_time(instant)),
            "Tue, 02 Jan 2024 03:04:05 GMT"
        );
    }

    #[test]
    fn parses_single_byte_ranges() {
        assert_eq!(
            parse_byte_range("bytes=1-3", 10),
            Ok(ByteRange { start: 1, end: 3 })
        );
        assert_eq!(
            parse_byte_range("bytes=7-", 10),
            Ok(ByteRange { start: 7, end: 9 })
        );
        assert_eq!(
            parse_byte_range("bytes=-3", 10),
            Ok(ByteRange { start: 7, end: 9 })
        );
        assert_eq!(
            parse_byte_range("bytes=7-99", 10),
            Ok(ByteRange { start: 7, end: 9 })
        );
    }

    #[test]
    fn rejects_unsatisfiable_ranges_and_ignores_unsupported_syntax() {
        assert_eq!(
            parse_byte_range("bytes=10-", 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=-0", 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=0-", 0),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=3-1", 10),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=0-1,4-5", 10),
            Err(RangeError::Invalid)
        );
        assert_eq!(parse_byte_range("items=0-1", 10), Err(RangeError::Invalid));
    }

    #[test]
    fn restricted_files_use_private_revalidating_cache() {
        let now = crate::util::local_now();
        let mut item = test_item("abc");
        item.password_hash = Some("hash".to_string());
        assert_eq!(
            file_cache_control(&item, now),
            HeaderValue::from_static("private, no-cache")
        );
        item.password_hash = None;
        item.max_visits = Some(1);
        assert_eq!(
            file_cache_control(&item, now),
            HeaderValue::from_static("private, no-cache")
        );
    }

    #[test]
    fn unrestricted_files_cache_until_expiry() {
        let now = crate::util::local_now();
        let mut item = test_item("abc");
        assert_eq!(
            file_cache_control(&item, now),
            HeaderValue::from_static("public, max-age=31536000")
        );
        item.expires_at = Some(now + Duration::seconds(30));
        assert_eq!(
            file_cache_control(&item, now),
            HeaderValue::from_static("public, max-age=30")
        );
        item.expires_at = Some(now - Duration::seconds(1));
        assert_eq!(
            file_cache_control(&item, now),
            HeaderValue::from_static("public, max-age=0")
        );
    }
}
