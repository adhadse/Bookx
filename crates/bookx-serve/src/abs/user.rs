//! The user object and the login payload, shaped like Audiobookshelf 2.38.0 sends them (field names
//! and types checked against `docs/audiobookshelf-captures/`).

use serde_json::{Value, json};

use super::auth::Who;
use super::{AbsConfig, AbsUser, ids, json_response};
use crate::http::Response;

/// What `user.token` says in a user object that is not the answer of a login. In Audiobookshelf it is the account's permanent
/// ("old") token, which is **not** the access token the client is using; the official app compares the two and, when they
/// are equal, takes its login for an old-style one and **asks for the password again**. Bookx has no permanent token unless
/// the owner allowed one for the account (`--abs-legacy-token`): that one is shown to the client that presents it (and the
/// answer says `isOldToken`, as Audiobookshelf's does); every other client gets [`NO_PERMANENT_TOKEN`], a fixed text that is
/// not a credential.
pub fn shown_token(who: &Who) -> String {
    if who.token.kind == bookx_core::contracts::TokenKind::Legacy {
        who.raw.clone()
    } else {
        NO_PERMANENT_TOKEN.to_string()
    }
}

/// See [`shown_token`].
pub const NO_PERMANENT_TOKEN: &str = "bookx-has-no-permanent-token";

/// The user object. `token` is the string the client authenticates with.
pub fn user_json(abs: &AbsConfig, u: &AbsUser, token: &str) -> Value {
    let (media_progress, bookmarks) = super::progress::user_extras(abs, u);
    json!({
        "id": u.id(abs),
        "username": u.name,
        "email": null,
        "type": "user",
        "token": token,
        "mediaProgress": media_progress,
        "seriesHideFromContinueListening": [],
        "bookmarks": bookmarks,
        "isActive": true,
        "isLocked": false,
        "lastSeen": null,
        "createdAt": abs.created_ms,
        "permissions": {
            "download": true,
            "update": false,
            "delete": false,
            "upload": false,
            "createEreader": false,
            "accessAllLibraries": true,
            "accessAllTags": true,
            "accessExplicitContent": true,
            "selectedTagsNotAccessible": false
        },
        "librariesAccessible": [],
        "itemTagsSelected": [],
        "hasOpenIDLink": false
    })
}

/// What a client keeps from `GET /api/authorize`, `POST /login` and `POST /auth/refresh`.
pub fn login_payload(abs: &AbsConfig, u: &AbsUser, token: &str) -> Value {
    json!({
        "user": user_json(abs, u, token),
        "userDefaultLibraryId": ids::library_id(&abs.secret),
        "serverSettings": server_settings(abs),
        "ereaderDevices": [],
        "Source": "bookx"
    })
}

/// The server settings object. The values are neutral: nothing here says how Bookx is set up.
pub fn server_settings(abs: &AbsConfig) -> Value {
    let mut v: Value = serde_json::from_str(SETTINGS).unwrap_or(Value::Null);
    v["version"] = json!(abs.compat_version);
    v
}

const SETTINGS: &str = r#"{
        "id": "server-settings",
        "scannerFindCovers": false,
        "scannerCoverProvider": "google",
        "scannerParseSubtitle": false,
        "scannerPreferMatchedMetadata": false,
        "scannerDisableWatcher": true,
        "storeCoverWithItem": false,
        "storeMetadataWithItem": false,
        "metadataFileFormat": "json",
        "rateLimitLoginRequests": 10,
        "rateLimitLoginWindow": 60000,
        "allowIframe": false,
        "backupPath": "",
        "backupSchedule": false,
        "backupsToKeep": 0,
        "maxBackupSize": 0,
        "loggerDailyLogsToKeep": 0,
        "loggerScannerLogsToKeep": 0,
        "homeBookshelfView": 1,
        "bookshelfView": 1,
        "podcastEpisodeSchedule": "0 * * * *",
        "sortingIgnorePrefix": false,
        "sortingPrefixes": ["the", "a"],
        "chromecastEnabled": false,
        "dateFormat": "MM/dd/yyyy",
        "timeFormat": "HH:mm",
        "language": "en-us",
        "allowedOrigins": [],
        "logLevel": 2,
        "version": "VERSION",
        "buildNumber": 1,
        "authLoginCustomMessage": null,
        "authActiveAuthMethods": ["local"],
        "authOpenIDIssuerURL": null,
        "authOpenIDAuthorizationURL": null,
        "authOpenIDTokenURL": null,
        "authOpenIDUserInfoURL": null,
        "authOpenIDJwksURL": null,
        "authOpenIDLogoutURL": null,
        "authOpenIDTokenSigningAlgorithm": "RS256",
        "authOpenIDButtonText": "Login with OpenId",
        "authOpenIDAutoLaunch": false,
        "authOpenIDAutoRegister": false,
        "authOpenIDMatchExistingBy": null,
        "timeZone": "UTC"
    }"#;

/// `GET /api/me` (the user object) and `/api/authorize` (the login payload without new tokens).
pub fn me(abs: &AbsConfig, who: &Who, authorize: bool) -> Response {
    let token = shown_token(who);
    let mut v = if authorize {
        login_payload(abs, &who.user, &token)
    } else {
        user_json(abs, &who.user, &token)
    };
    if who.token.kind == bookx_core::contracts::TokenKind::Legacy {
        let user = if authorize { &mut v["user"] } else { &mut v };
        user["isOldToken"] = json!(true);
    }
    json_response(200, &v)
}
