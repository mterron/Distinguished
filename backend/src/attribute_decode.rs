use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};

fn canonical(oid: &str) -> &str {
    match oid.strip_prefix("1.3.6.1.4.1.1466.115.121.1.") {
        Some("7") => "2.5.5.8",
        Some("24") => "2.5.5.11",
        Some("27") => "2.5.5.9",
        Some("5" | "8" | "9" | "10" | "28" | "40") => "2.5.5.10",
        _ => oid,
    }
}

pub fn decode(_name: &str, raw: &str, syntax: Option<&str>) -> Value {
    let mut summary = raw.to_owned();
    let mut interpreted = false;
    match syntax.map(canonical) {
        Some("2.5.5.8") => {
            if raw.eq_ignore_ascii_case("TRUE") {
                summary = "Yes".into();
                interpreted = true;
            } else if raw.eq_ignore_ascii_case("FALSE") {
                summary = "No".into();
                interpreted = true;
            }
        }
        Some("2.5.5.11") => {
            if let Some(date) = parse_generalized_time(raw) {
                summary = date;
                interpreted = true;
            }
        }
        Some("2.5.5.9" | "2.5.5.16") => {
            if let Ok(number) = raw.parse::<i64>() {
                summary = number.to_string();
                interpreted = true;
            }
        }
        Some("2.5.5.10" | "2.5.5.15" | "2.5.5.17") => {
            if let Some(encoded) = raw.strip_prefix("base64:") {
                if let Ok(bytes) = STANDARD.decode(encoded) {
                    summary = format!("Binary ({} bytes)", bytes.len());
                    interpreted = true;
                }
            }
        }
        _ => {}
    }
    json!({"summary":summary,"details":[],"raw":raw,"isStandardDecoded":interpreted})
}
fn parse_generalized_time(raw: &str) -> Option<String> {
    let core = raw.strip_suffix('Z')?;
    let (digits, fraction) = core
        .split_once('.')
        .map_or((core, None), |(a, b)| (a, Some(b)));
    if digits.len() != 14 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some(frac) = fraction {
        if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let date = NaiveDate::from_ymd_opt(
        digits[0..4].parse().ok()?,
        digits[4..6].parse().ok()?,
        digits[6..8].parse().ok()?,
    )?;
    let datetime = date.and_hms_opt(
        digits[8..10].parse().ok()?,
        digits[10..12].parse().ok()?,
        digits[12..14].parse().ok()?,
    )?;
    let utc: DateTime<Utc> = Utc.from_utc_datetime(&datetime);
    Some(
        utc.with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S %:z")
            .to_string(),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn summary(name: &str, raw: &str, syntax: Option<&str>) -> String {
        decode(name, raw, syntax)["summary"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    #[test]
    fn generalized_time_is_shown_in_local_time_for_any_attribute_name() {
        let expected = Utc
            .with_ymd_and_hms(2026, 6, 23, 2, 50, 53)
            .unwrap()
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S %:z")
            .to_string();
        for name in ["dSCorePropagationData", "customTimestamp", "whenCreated"] {
            let result = decode(name, "20260623025053.0Z", Some("2.5.5.11"));
            assert_eq!(result["summary"], expected);
            assert_eq!(result["raw"], "20260623025053.0Z");
            assert_eq!(result["isStandardDecoded"], true);
        }
    }
    #[test]
    fn without_a_syntax_values_stay_raw() {
        let result = decode("dSCorePropagationData", "20260623025053.0Z", None);
        assert_eq!(result["summary"], "20260623025053.0Z");
        assert_eq!(result["isStandardDecoded"], false);
    }
    #[test]
    fn invalid_generalized_time_stays_raw() {
        assert_eq!(
            summary("custom", "20260230000000Z", Some("2.5.5.11")),
            "20260230000000Z"
        );
        assert_eq!(
            summary("custom", "20260623025053", Some("2.5.5.11")),
            "20260623025053"
        );
    }
    #[test]
    fn boolean_syntax() {
        assert_eq!(summary("custom", "TRUE", Some("2.5.5.8")), "Yes");
        assert_eq!(summary("custom", "false", Some("2.5.5.8")), "No");
        assert_eq!(summary("custom", "maybe", Some("2.5.5.8")), "maybe");
    }
    #[test]
    fn binary_syntax_reports_size_or_stays_raw() {
        assert_eq!(
            summary("custom", "base64:AAEC", Some("2.5.5.10")),
            "Binary (3 bytes)"
        );
        assert_eq!(
            summary("custom", "base64:???", Some("2.5.5.10")),
            "base64:???"
        );
    }
    #[test]
    fn rfc_4517_syntaxes_decode_like_their_active_directory_equivalents() {
        let expected = Utc
            .with_ymd_and_hms(2026, 6, 23, 2, 50, 53)
            .unwrap()
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S %:z")
            .to_string();
        assert_eq!(
            summary(
                "modifyTimestamp",
                "20260623025053Z",
                Some("1.3.6.1.4.1.1466.115.121.1.24")
            ),
            expected
        );
        assert_eq!(
            summary(
                "hasSubordinates",
                "TRUE",
                Some("1.3.6.1.4.1.1466.115.121.1.7")
            ),
            "Yes"
        );
        assert_eq!(
            summary(
                "jpegPhoto",
                "base64:AAEC",
                Some("1.3.6.1.4.1.1466.115.121.1.28")
            ),
            "Binary (3 bytes)"
        );
        assert_eq!(
            summary(
                "userCertificate",
                "base64:AAEC",
                Some("1.3.6.1.4.1.1466.115.121.1.8")
            ),
            "Binary (3 bytes)"
        );
        assert_eq!(
            summary("cn", "TRUE", Some("1.3.6.1.4.1.1466.115.121.1.15")),
            "TRUE"
        );
        assert_eq!(
            decode("cn", "TRUE", Some("1.3.6.1.4.1.1466.115.121.1.15"))["isStandardDecoded"],
            false
        );
    }

    #[test]
    fn large_integers_are_not_reinterpreted() {
        assert_eq!(
            summary("any", "116444736000000000", Some("2.5.5.16")),
            "116444736000000000"
        );
    }
}
