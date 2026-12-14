use super::*;
use serde_json::json;
use std::{collections::HashSet, fs, io::Write};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

fn game(parts: serde_json::Value) -> Game {
    serde_json::from_value(json!({"targets":[],"sha":"","archives":[],"parts":parts})).unwrap()
}
#[test]
fn catalog_is_scoped_and_unique() {
    let list: Vec<Game> = serde_json::from_str(TABLE).unwrap();
    let mut paths = HashSet::new();
    let mut cores = HashMap::new();
    for g in &list {
        assert_eq!(hex::decode(&g.sha).unwrap().len(), 32);
        for t in &g.targets {
            assert!(t.core.starts_with("bazset.") || t.core.starts_with("EmDav."));
            assert!(t.path.ends_with(".rom"));
            assert!(!t.path.contains("..") && !t.path.contains(['\\', ':']));
            let mut parts = t.path.split('/');
            let platform = parts.next().unwrap();
            assert!(!matches!(platform, "" | "smashtv" | "nbajam" | "trog"));
            let folder = parts.next().unwrap();
            assert!(folder == "common" || folder == t.core);
            assert!(paths.insert(t.path.to_lowercase()));
            let id = (&t.version, platform);
            if let Some(old) = cores.insert(&t.core, id) {
                assert_eq!(old, id);
            }
        }
    }
    assert_eq!((cores.len(), paths.len(), list.len()), (56, 334, 320));
    assert_eq!(list.iter().filter(|g| g.has_recipe()).count(), 319);
}

#[test]
fn compressed_member_crc_slice_and_interleave() {
    let tmp = tempdir().unwrap();
    let mut z = ZipWriter::new(File::create(tmp.path().join("sets.ZIP")).unwrap());
    let data = b"abcdef";
    z.start_file(
        "../ignored.bin",
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
    )
    .unwrap();
    z.write_all(data).unwrap();
    z.finish().unwrap();
    let inputs = Inputs::scan(tmp.path(), &mut |_| {}).unwrap();
    let crc = crc32fast::hash(data);
    let g = game(
        json!([{"lanes":[{"hex":"303132","map":"10"},{"crc":crc,"offset":1,"length":3,"map":"01"}]},{"hex":"ff","repeat":2}]),
    );
    assert!(g.complete(&inputs));
    assert_eq!(g.assemble(&inputs).unwrap(), b"b0c1d2\xff\xff");
    assert!(
        game(json!([{"crc":crc,"offset":7}]))
            .assemble(&inputs)
            .is_err()
    );
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn word_lane_order_and_rejection() {
    let g =
        game(json!([{"lanes":[{"hex":"01020304","map":"1200"},{"hex":"05060708","map":"0012"}]}]));
    assert_eq!(
        g.assemble(&Inputs::default()).unwrap(),
        [6, 5, 2, 1, 8, 7, 4, 3]
    );
    let bad = game(json!([{"lanes":[{"hex":"01","map":"01"},{"hex":"02","map":"01"}]}]));
    assert!(bad.assemble(&Inputs::default()).is_err());
}
#[test]
fn ssv_quarters_are_woven_in_four_byte_runs() {
    let g:Game=serde_json::from_value(json!({"targets":[],"archives":[],"sha":"","size":32,"ssv":8,
       "parts":[{"at":0,"gfx":true,"hex":"0102030405060708"},{"at":8,"gfx":true,"hex":"090a0b0c0d0e0f10"}]})).unwrap();
    let data = g.assemble(&Inputs::default()).unwrap();
    assert_eq!(data[..8], [1, 2, 3, 4, 9, 10, 11, 12]);
    assert_eq!(data[16..24], [5, 6, 7, 8, 13, 14, 15, 16]);
}

#[test]
fn repair_preserves_original_and_verifies_backup() {
    let root = tempdir().unwrap();
    let dir = root.path().join("Assets/demo/common");
    fs::create_dir_all(&dir).unwrap();
    let target = dir.join("demo.rom");
    fs::write(&target, b"old").unwrap();
    let rel = "demo/common/demo.rom";
    let old = digest(b"old");
    let replace = || storage::commit(root.path(), rel, b"new", &digest(b"new"), Some(&old));
    replace().unwrap();
    let backup = root
        .path()
        .join(format!("Backups/PocketArcade/{rel}.{old}.bak"));
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(fs::read(&backup).unwrap(), b"old");
    fs::write(&backup, b"corrupt").unwrap();
    fs::write(&target, b"old").unwrap();
    assert!(replace().is_err());
    assert_eq!(fs::read(&target).unwrap(), b"old");
}
#[test]
fn stale_temp_and_wrong_digest_never_replace_anything() {
    let root = tempdir().unwrap();
    let dir = root.path().join("Assets/demo/common");
    fs::create_dir_all(&dir).unwrap();
    let tmp = dir.join("demo.rom.arcade-part");
    fs::write(&tmp, b"partial").unwrap();
    for hash in [digest(b"wrong"), digest(b"data")] {
        assert!(
            storage::commit(root.path(), "demo/common/demo.rom", b"data", &hash, None).is_err()
        );
    }
    assert_eq!(fs::read(&tmp).unwrap(), b"partial");
    assert!(!dir.join("demo.rom").exists());
    assert!(storage::checked(root.path(), "Assets/nope/../../Saves").is_err());
}
#[test]
fn missing_install_is_idempotent_and_audit_creates_nothing() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let inputs = Inputs::default();
    let mut g = game(json!([{"hex":"cafe"}]));
    g.sha = digest(&[0xca, 0xfe]);
    let target = Target {
        core: "bazset.Test".into(),
        version: "1".into(),
        path: "test/common/demo.rom".into(),
    };
    let run_once = |mode| {
        let mut stats = Stats::default();
        process(root, &g, &[&target], &inputs, mode, &mut stats, &mut |_| {}).unwrap();
        stats
    };
    assert_eq!(run_once(Mode::Audit).ready, 1);
    assert_eq!(root.read_dir().unwrap().count(), 0);
    assert_eq!(run_once(Mode::Missing).written, 1);
    assert_eq!(run_once(Mode::Repair).verified, 1);
    let dest = root.join("Assets").join(&target.path);
    fs::write(&dest, b"user file").unwrap();
    assert_eq!(run_once(Mode::Missing).kept, 1);
    assert_eq!(fs::read(&dest).unwrap(), b"user file");
    g.sha = digest(b"other");
    assert!(
        process(
            root,
            &g,
            &[&target],
            &inputs,
            Mode::Repair,
            &mut Stats::default(),
            &mut |_| {}
        )
        .is_err()
    );
    assert_eq!(fs::read(&dest).unwrap(), b"user file");
}
#[test]
fn version_drift_is_reported_and_skipped() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("Cores/bazset.Asuka");
    fs::create_dir_all(&path).unwrap();
    fs::write(
        path.join("core.json"),
        r#"{"core":{"metadata":{"version":"unknown","platform_ids":["asuka"]}}}"#,
    )
    .unwrap();
    let mut log = Vec::new();
    let result = run(tmp.path(), Mode::Repair, |s| log.push(s.to_string())).unwrap();
    assert_eq!(result.written, 0);
    assert!(log.iter().any(|line| line.contains("Skipped bazset.Asuka")));
    assert!(!tmp.path().join("Assets").exists());
}
#[cfg(unix)]
#[test]
fn does_not_follow_symlinks() {
    let tmp = tempdir().unwrap();
    std::os::unix::fs::symlink(tmp.path(), tmp.path().join("Assets")).unwrap();
    assert!(storage::checked(tmp.path(), "Assets/example/common/test.rom").is_err());
}
