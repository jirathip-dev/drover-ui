use serde_json::json;

use super::*;
use crate::calls::invoke_shared;
use crate::client::DroverFfiClient;
use crate::events::FfiEventsEnd;
use crate::models::{FfiRecentDone, FfiServerConfig, FfiTone};
use crate::repos::FfiRepoFilter;

fn said(value: &impl Wire) -> String {
    String::from_utf8(send(value)).unwrap()
}

#[test]
fn a_record_is_an_array_and_a_case_its_name() {
    let done = FfiRecentDone {
        repo: "atlas".into(),
        issue: 7,
        title: None,
        pr_number: Some(9),
        merge_sha: Some("a\"b".into()),
        merged_at: -1,
    };
    assert_eq!(said(&done), r#"["atlas",7,null,9,"a\"b",-1]"#);
    assert_eq!(said(&FfiTone::Accent), r#""Accent""#);
    assert_eq!(said(&FfiEventsEnd::More), r#"["More"]"#);
    assert_eq!(said(&FfiEventsEnd::PageLimit { reached: 4 }), r#"["PageLimit",4]"#);
    assert_eq!(said(&FfiRepoFilter::One("a".into())), r#"["One","a"]"#);
    assert_eq!(
        (said(&Vec::<u8>::new()), said(&vec![1_u8, 2]), said(&())),
        ("[]".into(), "[1,2]".into(), "null".into())
    );
}

#[test]
fn a_number_that_json_cannot_write_still_crosses() {
    for number in [f64::INFINITY, f64::NEG_INFINITY, 1.5, -0.0, f64::MAX, f64::MIN_POSITIVE] {
        assert_eq!(receive::<f64>(&send(&number)), Ok(number));
    }
    assert!(receive::<f32>(&send(&f32::NAN)).is_ok_and(f32::is_nan));
    assert_eq!(said(&f32::NEG_INFINITY), r#""-inf""#);
    assert_eq!(receive::<u64>(&send(&u64::MAX)), Ok(u64::MAX));
}

#[test]
fn a_number_keeps_every_digit() {
    for number in [90.285_714_285_714_29, 0.1 + 0.2, f64::from_bits(1), f64::MIN] {
        assert_eq!(receive::<f64>(&send(&number)), Ok(number));
    }
    for bits in [0x15AE_43FD, 0x95AE_43FD, 1, 0x7F7F_FFFF] {
        let number = f32::from_bits(bits);
        assert_eq!(receive::<f32>(&send(&number)), Ok(number));
    }
    assert_eq!(receive::<f32>(b"2"), Ok(2.0));
    assert!(receive::<f64>(b"null").is_err() && receive::<f32>(b"[1]").is_err());
}

#[test]
fn json_of_another_shape_is_refused_with_the_type_that_read_it() {
    let refused = |sent: Value| {
        receive::<FfiRecentDone>(sent.to_string().as_bytes())
            .unwrap_err()
            .to_string()
    };
    assert_eq!(refused(json!({})), "FfiRecentDone is not a list");
    assert_eq!(refused(json!(["atlas"])), "FfiRecentDone is too short");
    assert!(refused(json!(["atlas", -1])).starts_with("FfiRecentDone: invalid value"));
    assert_eq!(
        receive::<FfiTone>(br#""Beige""#).unwrap_err().to_string(),
        "FfiTone has no case Beige"
    );
    assert_eq!(
        receive::<FfiEventsEnd>(br#"["Late"]"#).unwrap_err().to_string(),
        "FfiEventsEnd has no case Late"
    );
    assert_eq!(receive::<Vec<u8>>(b"7").unwrap_err().to_string(), "not a list");
    assert!(receive::<u8>(b"{").is_err());
    assert_eq!(receive::<()>(b"null"), Ok(()));
    assert!(receive::<()>(b"7").is_err());
}

#[test]
fn a_shared_function_is_reached_by_name() {
    let asked = |name: &str, sent: Value| invoke_shared(name, sent.to_string().as_bytes());
    assert_eq!(asked("quota_tone", json!([0])), Ok(br#""Bad""#.to_vec()));
    assert_eq!(asked("quota_tone", json!([])), Err(local("call is too short")));
    assert_eq!(asked("quota_tone", json!(0)), Err(local("call is not a list")));
    assert_eq!(asked("no_such", json!([])), Err(local("no shared function no_such")));
}

#[tokio::test]
async fn a_client_request_is_reached_by_name() {
    let config = FfiServerConfig {
        base_url: "http://127.0.0.1:9".into(),
        bearer_token: None,
        retry_ms: 1_000,
        timeout_secs: 1,
        cache_path: None,
    };
    let client = DroverFfiClient::new(config).unwrap();
    let asked = async |name: &str, sent: &str| client.invoke(name.to_owned(), sent.into()).await;
    assert!(matches!(asked("health", "[]").await, Err(FfiError::Network { .. })));
    assert_eq!(asked("lane_tail", "[]").await, Err(local("call is too short")));
    assert_eq!(asked("no_such", "[]").await, Err(local("no client request no_such")));
}
