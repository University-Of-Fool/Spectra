use rand::Rng;
use time::{Duration, OffsetDateTime, PlainDateTime, UtcOffset};

pub fn local_now() -> PlainDateTime {
    let now = OffsetDateTime::now_local().expect("system local time offset is unavailable");
    now.date().with_time(now.time())
}

pub fn local_to_utc(local: PlainDateTime) -> OffsetDateTime {
    resolve_local_time(local, |instant| UtcOffset::local_offset_at(instant).ok())
        .expect("system local time offset is unavailable")
        .to_offset(UtcOffset::UTC)
}

pub fn parse_rfc3339_to_local(value: &str) -> anyhow::Result<PlainDateTime> {
    let instant = OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)?;
    let offset = UtcOffset::local_offset_at(instant)?;
    let local = instant.to_offset(offset);
    Ok(local.date().with_time(local.time()))
}

fn resolve_local_time(
    local: PlainDateTime,
    offset_at: impl Fn(OffsetDateTime) -> Option<UtcOffset>,
) -> Option<OffsetDateTime> {
    let approximate = local.assume_utc();
    let mut offsets = Vec::new();
    for instant in [
        approximate - Duration::days(1),
        approximate,
        approximate + Duration::days(1),
    ] {
        if let Some(offset) = offset_at(instant)
            && !offsets.contains(&offset)
        {
            offsets.push(offset);
        }
    }

    let candidates = offsets
        .into_iter()
        .map(|offset| local.assume_offset(offset))
        .collect::<Vec<_>>();
    let valid = candidates.iter().copied().filter(|candidate| {
        offset_at(*candidate) == Some(candidate.offset())
            && candidate.date().with_time(candidate.time()) == local
    });

    if let Some(earliest) = valid.min_by_key(|candidate| candidate.unix_timestamp()) {
        return Some(earliest);
    }

    // In a DST gap, the later instant uses the pre-transition offset and shifts forward.
    candidates
        .into_iter()
        .max_by_key(|candidate| candidate.unix_timestamp())
}

pub fn random_string(length: usize, charset: Option<&str>) -> String {
    let charset = charset
        .unwrap_or("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!@#$%^&*().-");
    let mut rng = rand::rng();
    let mut s = String::new();
    for _ in 0..length {
        let c = rng.random_range(0..charset.len());
        s.push(charset.chars().nth(c).unwrap());
    }
    s
}
pub fn random_password() -> String {
    random_string(16, None)
}

pub async fn check_turnstile(
    secret_token: &str,
    token: &str,
) -> anyhow::Result<(bool, Vec<String>)> {
    let client = reqwest::Client::new();
    let res = client
        .post("https://challenges.cloudflare.com/turnstile/v0/siteverify")
        .form(&[("secret", secret_token), ("response", token)])
        .send()
        .await?;
    let body = res.json::<serde_json::Value>().await?;
    Ok((
        body["success"].as_bool().unwrap_or(false),
        body["error-codes"]
            .as_array()
            .unwrap_or(&vec![])
            .iter()
            .map(|x| x.as_str().unwrap_or("").to_string())
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn new_york_offset(instant: OffsetDateTime) -> Option<UtcOffset> {
        let dst = datetime!(2024-03-10 07:00:00 UTC)..datetime!(2024-11-03 06:00:00 UTC);
        Some(UtcOffset::from_hms(if dst.contains(&instant) { -4 } else { -5 }, 0, 0).unwrap())
    }

    #[test]
    fn resolves_ordinary_local_time() {
        assert_eq!(
            resolve_local_time(datetime!(2024-01-15 12:00:00), new_york_offset),
            Some(datetime!(2024-01-15 17:00:00 UTC))
        );
    }

    #[test]
    fn resolves_dst_gap_with_pre_transition_offset() {
        let resolved = resolve_local_time(datetime!(2024-03-10 02:30:00), new_york_offset).unwrap();
        assert_eq!(resolved, datetime!(2024-03-10 07:30:00 UTC));
        let normalized = resolved.to_offset(new_york_offset(resolved).unwrap());
        assert_eq!(normalized.hour(), 3);
        assert_eq!(normalized.minute(), 30);
    }

    #[test]
    fn resolves_dst_fold_to_earliest_instant() {
        assert_eq!(
            resolve_local_time(datetime!(2024-11-03 01:30:00), new_york_offset),
            Some(datetime!(2024-11-03 05:30:00 UTC))
        );
    }

    #[test]
    fn returns_none_when_local_offset_is_unavailable() {
        assert_eq!(
            resolve_local_time(datetime!(2024-01-15 12:00:00), |_| None),
            None
        );
    }

    #[test]
    fn parses_rfc3339_into_server_local_time() {
        let instant = OffsetDateTime::now_utc();
        let input = instant
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let local = parse_rfc3339_to_local(&input).unwrap();
        let offset = UtcOffset::local_offset_at(instant).unwrap();
        let expected = instant.to_offset(offset);
        assert_eq!(local, expected.date().with_time(expected.time()));
    }
}
