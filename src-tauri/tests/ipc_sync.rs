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
}
