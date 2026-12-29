//! Общие Tauri-независимые модули: компилируются тестами safety-core через #[path].

#![allow(dead_code)]
#[path = "../../../src-tauri/src/archive_policy.rs"]
mod archive_policy;
#[path = "../../../src-tauri/src/backup.rs"]
mod backup;
#[path = "../../../src-tauri/src/durable.rs"]
mod durable;
#[path = "../../../src-tauri/src/safe_path.rs"]
mod safe_path;
#[path = "../../../src-tauri/src/save_safety.rs"]
mod save_safety;

#[path = "../../../src-tauri/src/resource_lock.rs"]
mod resource_lock;

#[path = "../../../src-tauri/src/download.rs"]
mod download;

#[path = "../../../src-tauri/src/operation_outcome.rs"]
mod operation_outcome;

#[cfg(test)]
#[path = "../../../src-tauri/src/ryuu_auth.rs"]
mod ryuu_auth;

#[path = "../../../src-tauri/src/external_vbs_plan.rs"]
mod external_vbs_plan;

#[path = "../../../src-tauri/src/local_cloud_core.rs"]
mod local_cloud_core;

#[path = "../../../src-tauri/src/update_core.rs"]
mod update_core;

#[path = "../../../src-tauri/src/uefi_transaction.rs"]
mod uefi_transaction;

#[path = "../../../src-tauri/src/uefi_files.rs"]
mod uefi_files;

#[path = "../../../src-tauri/src/startup_policy.rs"]
mod startup_policy;

#[path = "../../../src-tauri/src/bcd_policy.rs"]
mod bcd_policy;

#[path = "../../../src-tauri/src/windows_probe_core.rs"]
mod windows_probe_core;

#[cfg(test)]
mod archive_policy_tests {
    use super::archive_policy::{SevenZPolicy, MAX_BYTES};
    use std::io::Cursor;

    #[test]
    fn sevenz_policy_rejects_traversal_duplicates_and_links() {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("out");
        let mut policy = SevenZPolicy::new(&out, 0);
        assert!(policy
            .check_entry("../outside.txt", 4, 4, false, false, 0)
            .is_err());
        assert!(policy
            .check_entry("good.txt", 4, 4, false, false, 0)
            .is_ok());
        assert!(policy
            .check_entry("GOOD.TXT", 4, 4, false, false, 0)
            .is_err());
        assert!(policy.check_entry("anti", 0, 0, false, true, 0).is_err());
        assert!(policy
            .check_entry("link", 0, 0, false, false, 0x400)
            .is_err());
        assert!(policy
            .check_entry("symlink", 0, 0, false, false, 0o120777 << 16)
            .is_err());
        assert_eq!(std::fs::read_dir(&out).map(|d| d.count()).unwrap_or(0), 0);
    }

    #[test]
    fn sevenz_policy_writes_entry_and_checks_size() {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("out");
        let mut policy = SevenZPolicy::new(&out, 0);
        policy
            .check_entry("game/slot.dat", 4, 4, false, false, 0)
            .unwrap();
        policy
            .write_entry("game/slot.dat", 4, false, &mut Cursor::new(b"data"))
            .unwrap();
        assert_eq!(std::fs::read(out.join("game/slot.dat")).unwrap(), b"data");
        policy
            .check_entry("bad.dat", 5, 5, false, false, 0)
            .unwrap();
        assert!(policy
            .write_entry("bad.dat", 5, false, &mut Cursor::new(b"data"))
            .is_err());
    }

    #[test]
    fn sevenz_policy_rejects_extreme_compression_ratio() {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("out");
        let mut policy = SevenZPolicy::new(&out, 0);
        assert!(policy
            .check_entry("zeros.bin", 2 * 1024 * 1024, 100, false, false, 0)
            .is_err());

        let mut archive = SevenZPolicy::new(&out, 100);
        archive
            .check_entry("big.bin", 2 * 1024 * 1024, 2 * 1024 * 1024, false, false, 0)
            .unwrap();
        assert!(archive.finish().is_err());

        let mut oversized = SevenZPolicy::new(&out, 0);
        assert!(oversized
            .check_entry("huge.bin", MAX_BYTES + 1, MAX_BYTES + 1, false, false, 0)
            .is_err());
    }
}
