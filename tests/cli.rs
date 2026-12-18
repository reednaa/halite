//! End-to-end CLI tests use a fixed salt range and require no GPU or RPC.
use serde_json::Value;
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_halite"))
        .args(["--backend", "cpu", "--threads", "1", "--json"])
        .args(args)
        .output()
        .unwrap()
}

fn json(args: &[&str]) -> Value {
    let out = run(args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn foundry_example() {
    let result = json(&[
        "--init-code",
        "0x60006000f3",
        "--prefix",
        "cafe",
        "--start",
        "0",
        "--attempts",
        "8086",
    ]);
    let best = &result["best"];
    assert_eq!(
        best["address"],
        "0xcAFEf4a6c673e5420e4232f5F31BbB5EC897EA54"
    );
    assert_eq!(best["counter"], 8085);
    assert_eq!(result["reason"], "matched");
    assert_eq!(result["attempts"], 8086);
    let salt = best["salt"].as_str().unwrap();
    let hash = result["init_code_hash"].as_str().unwrap();
    let checked = json(&[
        "--init-code-hash",
        hash,
        "--salt",
        salt,
        "--contains",
        "AfEf4",
    ]);
    assert_eq!(checked["matches"], true);
    assert_eq!(checked["address"], best["address"]);
    assert_eq!(checked["salt"], salt);
}

#[test]
fn invalid_inputs() {
    for args in [
        &["--init-code", "0x0"][..],
        &["--init-code-hash", "0xdeadbeef"],
        &["--init-code", "00", "--deployer", "01"],
        &["--init-code", "00", "--salt", "01"],
        &["--init-code", "00", "--prefix", "0x"],
        &["--init-code", "00", "--contains", "gg"],
        &["--init-code", "00", "--postfix", "c", "--contains", "af"],
        &["--init-code", "00", "--prefix", "a", "--stop-zeros", "1"],
        &[
            "--init-code",
            "00",
            "--start",
            "18446744073709551615",
            "--attempts",
            "2",
        ],
    ] {
        let out = run(args);
        assert!(!out.status.success() && !out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn checkpoint_across_carry_matches_uninterrupted_search() {
    let folder = std::env::temp_dir().join(format!("halite-test-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let checkpoint = folder.join("run.json");
    let cp = checkpoint.to_str().unwrap();
    let records = folder.join("events.jsonl");
    let log = records.to_str().unwrap();
    let first = json(&[
        "-i",
        "00",
        "--start",
        "0xfffffabc",
        "--attempts",
        "2200",
        "--checkpoint",
        cp,
        "--output",
        log,
    ]);
    assert_eq!(first["next_counter"], 0xfffffabcu64 + 2200);
    let saved = std::fs::read(cp).unwrap();
    assert!(
        !run(&["-i", "00", "--checkpoint", cp, "--attempts", "1"])
            .status
            .success()
    );
    assert!(
        !run(&["--resume", cp, "--output", cp, "--attempts", "1"])
            .status
            .success()
    );
    assert_eq!(std::fs::read(cp).unwrap(), saved);
    let second = json(&["--resume", cp, "--attempts", "4001", "--output", log]);
    let full = json(&[
        "--init-code",
        "0x00",
        "--start",
        "0xfffffabc",
        "--attempts",
        "6201",
    ]);
    assert_eq!(second["next_counter"], full["next_counter"]);
    assert_eq!(second["start"], first["next_counter"]);
    assert_eq!(second["best"]["salt"], full["best"]["salt"]);
    let events = std::fs::read_to_string(log).unwrap();
    let last: Value = serde_json::from_str(events.lines().last().unwrap()).unwrap();
    assert_eq!(last["best"]["address"], full["best"]["address"]);
    std::fs::remove_file(records).unwrap();
    std::fs::remove_file(checkpoint).unwrap();
    std::fs::remove_dir(folder).unwrap();
}

#[test]
fn prefix_ranking_resumes_and_verifies() {
    for mode in ["--most-zeros", "--most-leading-zeros"] {
        let path =
            std::env::temp_dir().join(format!("halite-{}{mode}.checkpoint", std::process::id()));
        let cp = path.to_str().unwrap();
        let args = ["-i", "00", "--prefix", "0xA", mode, "--start", "0"];
        let first = json(&[&args[..], &["--attempts", "50000", "--checkpoint", cp]].concat());
        assert_eq!(first["attempts"], 50000);
        let resumed = json(&["--resume", cp, "--attempts", "50001"]);
        let full = json(&[&args[..], &["--attempts", "100001"]].concat());
        let hit = &full["best"];
        assert_eq!(resumed["best"]["salt"], hit["salt"]);
        let addr = hit["address"].as_str().unwrap().to_lowercase();
        assert!(addr.starts_with("0xa"));
        let run = addr[3..].bytes().take_while(|&c| c == b'0').count();
        assert_eq!(hit["zero_run_digits"], run);
        if mode == "--most-leading-zeros" {
            assert_eq!(hit["score"], run);
        }
        let verified = json(&[
            "-i",
            "00",
            "--prefix",
            "a",
            mode,
            "--salt",
            hit["salt"].as_str().unwrap(),
        ]);
        assert_eq!(verified["matches"], true);
        assert_eq!(verified["score"], hit["score"]);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn ranking_conflicts() {
    for args in [
        &["--most-zeros", "--most-leading-zeros"][..],
        &["--most-leading-zeros", "--stop-zeros", "1"],
        &["--most-leading-zeros", "--contains", "a"],
        &["--most-zeros", "--postfix", "a"],
    ] {
        assert!(
            !run(&[&["-i", "00", "--attempts", "1"][..], args].concat())
                .status
                .success()
        );
    }
}

#[test]
fn target_accounts_for_partial_prefix_bytes() {
    for (prefix, possible) in [("000", true), ("00a", false), ("0a0", false)] {
        let result = run(&[
            "-i",
            "00",
            "--most-zeros",
            "--prefix",
            prefix,
            "--stop-zeros",
            "20",
            "--attempts",
            "1",
        ]);
        assert_eq!(result.status.success(), possible, "{prefix}");
        if !possible {
            assert!(String::from_utf8_lossy(&result.stderr).contains("at most 19 zero bytes"));
        }
    }
}
