use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::is_valid_segment_bytes;
use crate::error::ClientError;

/// Apple push service that issued a token: `Sandbox` for Xcode debug builds, `Production` for `TestFlight`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ApnsEnv {
    Sandbox,
    Production,
}

impl ApnsEnv {
    /// Reads `aps-environment` from an embedded provisioning profile; store builds ship without one.
    #[must_use]
    pub fn from_profile(profile: Option<&[u8]>) -> Self {
        let text = String::from_utf8_lossy(profile.unwrap_or_default());
        let value = text
            .split_once("<key>aps-environment</key>")
            .and_then(|(_, rest)| rest.trim_start().strip_prefix("<string>")?.split_once("</string>"));
        match value {
            Some(("development", _)) => Self::Sandbox,
            _ => Self::Production,
        }
    }
}

/// Live Activity token registered with `POST /api/v1/push/apns/activity`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityToken {
    Start,
    Update { activity_id: String, pinned: bool },
}

/// Answer to an APNs registration; `enabled` is false while the server cannot send pushes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ApnsRegistration {
    pub registered: bool,
    pub enabled: bool,
}

/// Lowercase hex form of the token bytes Apple hands to the app.
#[must_use]
pub fn apns_token_hex(token: &[u8]) -> String {
    let digit = |nibble: u8| char::from_digit(nibble.into(), 16);
    token
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0xF])
        .filter_map(digit)
        .collect()
}

/// Whether remote alerts reach this device, and the line that says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushStatus {
    pub on: bool,
    pub note: String,
}

/// Reports push as on only after iOS, Apple and the server have all accepted this device.
#[must_use]
pub fn push_status(
    wanted: bool,
    permitted: bool,
    has_token: bool,
    apple_error: Option<&str>,
    reply: Option<ApnsRegistration>,
    error: Option<&ClientError>,
) -> PushStatus {
    let off = |note: &str| PushStatus {
        on: false,
        note: note.to_owned(),
    };
    if !wanted {
        return off("Off");
    }
    if !permitted {
        return off("Allow notifications in iOS Settings");
    }
    if let Some(reason) = apple_error {
        return off(&format!("Apple refused this device: {reason}"));
    }
    if !has_token {
        return off("Waiting for Apple");
    }
    if let Some(error) = error {
        return off(&failure_note(error));
    }
    match reply {
        None => off("Registering…"),
        Some(ApnsRegistration { registered: false, .. }) => off("The server did not register this device"),
        Some(ApnsRegistration { enabled: false, .. }) => off("iOS push is turned off on the server"),
        Some(_) => PushStatus {
            on: true,
            note: "On".to_owned(),
        },
    }
}

fn failure_note(error: &ClientError) -> String {
    match error {
        ClientError::Http {
            status: 404 | 405 | 501,
            ..
        } => "This server does not support iOS push".to_owned(),
        ClientError::Http { status: 401 | 403, .. } => "The server refused this device".to_owned(),
        ClientError::Network { .. } => "Could not reach the server".to_owned(),
        other => format!("Registration failed: {other}"),
    }
}

/// Place in the app a widget, Live Activity or notification opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLink {
    Ask { id: String },
    Status,
    Lanes,
    Fleet,
}

impl DeepLink {
    /// Parses `drover://asks/<id>`, `drover://status`, `drover://lanes` or `drover://fleet`, refusing anything else.
    #[must_use]
    pub fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("drover") {
            return None;
        }
        match rest.strip_suffix('/').unwrap_or(rest) {
            "status" => Some(Self::Status),
            "lanes" => Some(Self::Lanes),
            "fleet" => Some(Self::Fleet),
            path => Self::ask(path.strip_prefix("asks/")?),
        }
    }

    /// URL form accepted by [`Self::parse`].
    #[must_use]
    pub fn url(&self) -> String {
        match self {
            Self::Ask { id } => format!("drover://asks/{id}"),
            Self::Status => "drover://status".to_owned(),
            Self::Lanes => "drover://lanes".to_owned(),
            Self::Fleet => "drover://fleet".to_owned(),
        }
    }

    fn ask(id: &str) -> Option<Self> {
        is_valid_segment_bytes(id.as_bytes()).then(|| Self::Ask { id: id.to_owned() })
    }
}

/// The only facts kept from a notification: where it leads, and whether the open board raises the same alert itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushAlert {
    pub link: DeepLink,
    pub shown_in_app: bool,
}

impl PushAlert {
    /// Parses a notification's `userInfo` JSON, refusing payloads whose link and ask id disagree.
    #[must_use]
    pub fn parse(user_info: &str) -> Option<Self> {
        let info: Value = serde_json::from_str(user_info).ok()?;
        let field = |key: &str| info.get(key).and_then(Value::as_str);
        let kind = field("kind").unwrap_or_default();
        let ask_id = field("ask_id");
        let link = match (field("url"), kind) {
            (Some(url), _) => DeepLink::parse(url)?,
            (None, "ask") => DeepLink::ask(ask_id?)?,
            (None, "disk" | "rate-limit" | "drive-error" | "recovery") => DeepLink::Status,
            (None, _) => return None,
        };
        if let (DeepLink::Ask { id }, Some(named)) = (&link, ask_id)
            && id != named
        {
            return None;
        }
        let shown_in_app = kind == "ask" && matches!(link, DeepLink::Ask { .. });
        Some(Self { link, shown_in_app })
    }
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "push_props.rs"]
mod props;
