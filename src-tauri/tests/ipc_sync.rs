//! Account IPC permissions and garbage arguments through Tauri's mock runtime.

#![cfg(test)]

mod common;

use common::{call, fixture, is_acl_denial, window};
use serde_json::json;

#[test]
fn sync_account_commands_are_main_only_and_refuse_bad_input_before_touching_credentials() {
    let fixture = fixture();
    let main = window(&fixture, "main");
    assert_eq!(
        call(&main, "sync_status", json!({})).unwrap(),
        json!({"status": "local", "login": null, "server": null, "fileCredentials": false})
    );
    for label in ["capture", "settings"] {
        let other = window(&fixture, label);
        for command in [
            "sync_status",
            "sync_now",
            "sync_login",
            "sync_list_quarantine",
            "sync_list_conflicts",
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
        ] {
            assert!(is_acl_denial(
                &call(&other, command, json!({})).unwrap_err()
            ));
        }
    }
    assert_eq!(
        call(
            &main,
            "sync_login",
            json!({"server":"http://example.test","login":"fixture","password":"fixture"})
        )
        .unwrap_err(),
        json!({"code":"sync_server_address"})
    );
    assert_eq!(
        call(
            &main,
            "sync_login",
            json!({"server":"https://example.test","login":"fixture","password":""})
        )
        .unwrap_err(),
        json!({"code":"sync_login_refused"})
    );
    assert!(call(&main, "sync_login", json!({"server":27,"login":null})).is_err());
    assert_eq!(
        call(&main, "sync_reissue_status", json!({})).unwrap(),
        json!("none")
    );
    for command in ["sync_prepare_reissue", "sync_delete_account"] {
        assert_eq!(
            call(&main, command, json!({"password":""})).unwrap_err(),
            json!({"code":"sync_login_refused"})
        );
        assert!(call(&main, command, json!({"password":["fixture"]})).is_err());
    }
    assert_eq!(
        call(&main, "sync_list_quarantine", json!({})).unwrap(),
        json!([])
    );
    assert!(
        call(
            &main,
            "sync_list_quarantine",
            json!({"after":{"id":"wrong"}})
        )
        .is_err()
    );
    assert!(call(&main, "sync_restore_quarantine", json!({"id":"wrong"})).is_err());
    assert!(call(&main, "sync_discard_quarantine", json!({"id":"wrong"})).is_err());
    assert!(call(&main, "sync_list_conflicts", json!({"id":"wrong"})).is_err());
    let invoke_credentials =
        |action| call(&main, "sync_credentials_action", json!({"action":action}));
    assert_eq!(invoke_credentials(json!({"kind":"prepareRegistration","server":"https://example.test","login":"fixture","password":""})).unwrap_err(), json!({"code":"sync_new_password_length"}));
    assert_eq!(invoke_credentials(json!({"kind":"prepareRecovery","server":"https://example.test","login":"fixture","oldWords":"","password":"my long passphrase"})).unwrap_err(), json!({"code":"sync_recovery_words_invalid"}));
    assert_eq!(invoke_credentials(json!({"kind":"changePassword","currentPassword":"x","newPassword":"my long passphrase","revokeOthers":false})).unwrap_err(), json!({"code":"sync_login_refused"}));
    assert!(invoke_credentials(json!({"kind":"saveKit","path":"/arbitrary/path"})).is_err());
    assert!(invoke_credentials(json!({"kind":"arbitraryAction"})).is_err());
    let options = call(&main, "sync_credentials_status", json!({})).unwrap();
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
