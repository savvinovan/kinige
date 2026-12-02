//! Structural check (KINIG-48): every Tauri command that touches `Store` must be `async` (`#[tauri::command(async)]`
//! or `async fn`) so SQLite locks and disk I/O never stall the Tauri main thread.

#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_tauri_command_touching_store_is_async() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&src_dir, &mut files);
    files.sort();

    let mut violations = Vec::new();
    let mut checked = 0usize;

    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let mut i = 0;
        while i < lines.len() {
            let trimmed = lines[i].trim();
            if trimmed.starts_with("#[tauri::command") {
                let attr_is_async = trimmed.contains("async");
                let mut j = i + 1;
                while j < lines.len() && lines[j].trim().starts_with('#') {
                    j += 1;
                }
                let mut sig = String::new();
                let sig_start = j;
                while j < lines.len() {
                    sig.push_str(lines[j]);
                    sig.push(' ');
                    if lines[j].contains('{') {
                        break;
                    }
                    j += 1;
                }
                let fn_is_async = sig.contains("async fn ");
                let uses_store = sig.contains("State<'_, Store>") || sig.contains("State<Store>");
                if uses_store {
                    checked += 1;
                    if !attr_is_async && !fn_is_async {
                        let rel = file
                            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
                            .unwrap()
                            .display();
                        violations.push(format!("{rel}:{}", sig_start + 1));
                    }
                }
            }
            i += 1;
        }
    }

    assert!(
        checked >= 30,
        "expected to audit at least 30 Store commands, found {checked}"
    );
    assert!(
        violations.is_empty(),
        "sync #[tauri::command] touching Store must be #[tauri::command(async)] or async fn: {violations:?}"
    );
}
