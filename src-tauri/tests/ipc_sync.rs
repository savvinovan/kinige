//! Account IPC permissions and garbage arguments through Tauri's mock runtime.

#![cfg(test)]

mod common;

use common::{call, fixture, is_acl_denial, window};
use serde_json::json;

#[test]
fn sync_account_commands_are_window_scoped_and_refuse_bad_input_before_touching_credentials() {
    let fixture = fixture();
    let main = window(&fixture, "main");
    let settings = window(&fixture, "settings");
    let capture = window(&fixture, "capture");
    let expected_status =
        json!({"status": "local", "login": null, "server": null, "fileCredentials": false});
    assert_eq!(
        call(&main, "sync_status", json!({})).unwrap(),
        expected_status
    );
    assert_eq!(
        call(&settings, "sync_status", json!({})).unwrap(),
        expected_status
    );
    let settings_only = [
        "sync_now",
        "sync_login",
        "sync_list_quarantine",
        "sync_restore_quarantine",
        "sync_discard_quarantine",
        "sync_sign_out",
        "sync_delete_account",
        "sync_reissue_status",
        "sync_prepare_reissue",
        "sync_save_reissue",
        "sync_submit_reissue",
        "sync_cancel_reissue",
        "sync_credentials_status",
        "sync_credentials_action",
    ];
    for command in settings_only {
        assert!(
            is_acl_denial(&call(&main, command, json!({})).unwrap_err()),
            "main should be denied {command}"
        );
        assert!(
            is_acl_denial(&call(&capture, command, json!({})).unwrap_err()),
            "capture should be denied {command}"
        );
    }
    assert!(is_acl_denial(
        &call(&capture, "sync_status", json!({})).unwrap_err()
    ));
    assert!(is_acl_denial(
        &call(&capture, "sync_list_conflicts", json!({})).unwrap_err()
    ));
    assert!(is_acl_denial(
        &call(&settings, "sync_list_conflicts", json!({})).unwrap_err()
    ));
    assert_eq!(
        call(
            &settings,
            "sync_login",
            json!({"server":"http://example.test","login":"fixture","password":"fixture"})
        )
        .unwrap_err(),
        json!({"code":"sync_server_address"})
    );
    assert_eq!(
        call(
            &settings,
            "sync_login",
            json!({"server":"https://example.test","login":"fixture","password":""})
        )
        .unwrap_err(),
        json!({"code":"sync_login_refused"})
    );
    assert!(call(&settings, "sync_login", json!({"server":27,"login":null})).is_err());
    assert_eq!(
        call(&settings, "sync_reissue_status", json!({})).unwrap(),
        json!("none")
    );
    for command in ["sync_prepare_reissue", "sync_delete_account"] {
        assert_eq!(
            call(&settings, command, json!({"password":""})).unwrap_err(),
            json!({"code":"sync_login_refused"})
        );
        assert!(call(&settings, command, json!({"password":["fixture"]})).is_err());
    }
    assert_eq!(
        call(&settings, "sync_list_quarantine", json!({})).unwrap(),
        json!([])
    );
    assert!(
        call(
            &settings,
            "sync_list_quarantine",
            json!({"after":{"id":"wrong"}})
        )
        .is_err()
    );
    assert!(call(&settings, "sync_restore_quarantine", json!({"id":"wrong"})).is_err());
    assert!(call(&settings, "sync_discard_quarantine", json!({"id":"wrong"})).is_err());
    assert!(call(&main, "sync_list_conflicts", json!({"id":"wrong"})).is_err());
    let invoke_credentials = |action| {
        call(
            &settings,
            "sync_credentials_action",
            json!({"action":action}),
        )
    };
    assert_eq!(invoke_credentials(json!({"kind":"prepareRegistration","server":"https://example.test","login":"fixture","password":""})).unwrap_err(), json!({"code":"sync_new_password_length"}));
    assert_eq!(invoke_credentials(json!({"kind":"prepareRecovery","server":"https://example.test","login":"fixture","oldWords":"","password":"my long passphrase"})).unwrap_err(), json!({"code":"sync_recovery_words_invalid"}));
    assert_eq!(invoke_credentials(json!({"kind":"changePassword","currentPassword":"x","newPassword":"my long passphrase","revokeOthers":false})).unwrap_err(), json!({"code":"sync_login_refused"}));
    assert!(invoke_credentials(json!({"kind":"saveKit","path":"/arbitrary/path"})).is_err());
    assert!(invoke_credentials(json!({"kind":"arbitraryAction"})).is_err());
    let options = call(&settings, "sync_credentials_status", json!({})).unwrap();
    assert!(
        options["minPasswordChars"]
            .as_u64()
            .is_some_and(|min| min > 0)
    );
    assert!(options["pending"].is_null());
    assert_eq!(
        invoke_credentials(json!({"kind":"saveKit"})).unwrap_err(),
        json!({"code":"sync_credential_pending"})
    );
}
