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

const CALLER: &str = "0x1111111111111111111111111111111111111111";

#[test]
fn custom_proxy_and_packed_caller() {
    // cast keccak, cast create2, then cast compute-address --nonce 1.
    let proxy_hash = format!("0x{}", "77".repeat(32));
    let args = [
        "--create3",
        "--deployer",
        CALLER,
        "--proxy-init-code-hash",
        &proxy_hash,
        "--salt-hash-prefix",
        CALLER,
    ];
    let result = json(
        &[
            &args[..],
            &["--start", "0", "--attempts", "8", "--prefix", "f3cf6d2a"],
        ]
        .concat(),
    );
    assert_eq!(result["method"], "create3");
    assert_eq!(result["salt_derivation"], "keccak");
    assert_eq!(result["proxy_init_code_hash"], proxy_hash);
    assert!(result.get("init_code_hash").is_none());
    let best = &result["best"];
    assert_eq!(best["counter"], 1);
    assert_eq!(
        best["address"],
        "0xF3Cf6d2acCE3eCb6216fe3993B5c6294E9800f14"
    );
    assert_eq!(best["proxy"], "0xaf7133F209fB1FC13c6a1542970227eabb05a034");
    assert_eq!(
        best["effective_salt"],
        "0x5f8770c2413473708dbdc47ac14a9ff677d97b2cbe546cc465b146dfc075a643"
    );
    let salt = format!("0x{:064x}", 1);
    assert_eq!(best["salt"], salt);
    let checked = json(&[&args[..], &["--salt", &salt]].concat());
    for name in ["salt", "effective_salt", "address", "proxy"] {
        assert_eq!(checked[name], best[name]);
    }
}

#[test]
fn createx_generates_raw_salts_and_replays_them() {
    let args = [
        "--createx",
        "--create3",
        "--caller",
        CALLER,
        "--chain-id",
        "8453",
    ];
    let hit = json(
        &[
            &args[..],
            &[
                "--start",
                "0xffabcdfefefdfcfb",
                "--attempts",
                "1",
                "--salt-prefix",
                "0x111111111111111111111111111111111111111101123456",
            ],
        ]
        .concat(),
    );
    assert_eq!(
        hit["deployer"],
        "0xba5Ed099633D3B313e4D5F7bdc1305d3c28ba5Ed"
    );
    assert_eq!(hit["salt_derivation"], "createx");
    assert_eq!(hit["caller"], CALLER);
    let best = &hit["best"];
    assert_eq!(
        best["address"],
        "0x9778B8dB1B0BD0992587e937Bd7A8172C9B47BC9"
    );
    let raw = best["salt"].as_str().unwrap();
    let checked = json(&[
        "--createx",
        "--create3",
        "--caller",
        CALLER,
        "--chain-id",
        "0x2105",
        "--salt",
        raw,
    ]);
    assert_eq!(checked["address"], best["address"]);
    assert_eq!(checked["effective_salt"], best["effective_salt"]);
    let generated = json(&[&args[..], &["--attempts", "1"]].concat());
    assert!(
        generated["salt_prefix"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{CALLER}01"))
    );
    let unbound = json(&["--createx", "-i", "00", "--start", "0", "--attempts", "1"]);
    let hashed = json(&[
        "--deployer",
        hit["deployer"].as_str().unwrap(),
        "-i",
        "00",
        "--derive-salt",
        "0x",
        "--start",
        "0",
        "--attempts",
        "1",
    ]);
    assert_eq!(unbound["best"], hashed["best"]);
}

#[test]
fn legacy_caller_alias_and_uint256_chain_id() {
    let legacy = json(&["-i", "00", "--caller", "ab", "--attempts", "1"]);
    assert_eq!(legacy["salt_prefix"], format!("0xab{}", "00".repeat(23)));
    let max = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
    let chain = json(&[
        "--createx",
        "-i",
        "00",
        "--chain-id",
        max,
        "--start",
        "0",
        "--attempts",
        "1",
    ]);
    assert_eq!(chain["chain_id"], format!("0x{}", "ff".repeat(32)));
    assert_eq!(
        chain["salt_prefix"],
        format!("0x{}01000000", "00".repeat(20))
    );
}

#[test]
fn factory_input_errors() {
    let bad_flag = format!("0x{}02{}", "00".repeat(20), "00".repeat(11));
    let zero = format!("0x{}", "00".repeat(32));
    let overflow = format!("0x1{}", "00".repeat(32));
    for args in [
        &["--create3"][..],
        &["--create3", "--deployer", CALLER, "--init-code", "00"],
        &[
            "--create3",
            "--deployer",
            CALLER,
            "--proxy-init-code-hash",
            "00",
        ],
        &["--createx", "--create3", "--proxy-init-code-hash", &zero],
        &[
            "--createx",
            "--create3",
            "--caller",
            CALLER,
            "--salt",
            &zero,
        ],
        &["--createx", "--create3", "--salt", &bad_flag],
        &["--createx", "--create3", "--chain-id", "1", "--salt", &zero],
        &["--createx", "-i", "00", "--chain-id", &overflow],
        &["--createx", "-i", "00", "--chain-id", "0x"],
        &[
            "--createx",
            "-i",
            "00",
            "--chain-id",
            "1",
            "--salt-prefix",
            CALLER,
        ],
        &["--createx", "-i", "00", "--salt-hash-prefix", "ab"],
        &["-i", "00", "--salt-hash-prefix", "0xz"],
        &["-i", "00", "--chain-id", "1"],
        &["-i", "00", "--proxy-init-code-hash", &zero],
        &["-i", "00", "--caller", CALLER, "--salt-prefix", "0x"],
    ] {
        let out = if args.contains(&"--salt") {
            run(args)
        } else {
            run(&[args, &["--attempts", "1"]].concat())
        };
        assert!(!out.status.success() && !out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn factory_resume_restores_the_same_search() {
    let long = "ab".repeat(107);
    let hash = "77".repeat(32);
    let cases = [
        &[
            "--createx",
            "--create3",
            "--caller",
            CALLER,
            "--chain-id",
            "1",
        ][..],
        &["--createx", "-i", "ab", "--caller", CALLER],
        &[
            "--create3",
            "--deployer",
            CALLER,
            "--proxy-init-code-hash",
            &hash,
            "--salt-hash-prefix",
            &long,
        ],
        &["-i", "00", "--salt-hash-prefix", "0x"],
        &["--create3", "--deployer", CALLER],
        &["-i", "00"],
    ];
    for (index, args) in cases.iter().enumerate() {
        let path = std::env::temp_dir().join(format!(
            "halite-factory-{}-{index}.checkpoint",
            std::process::id()
        ));
        let cp = path.to_str().unwrap();
        let log = path.with_extension("jsonl");
        let first = json(
            &[
                *args,
                &[
                    "--start",
                    "0xfffffff0",
                    "--attempts",
                    "19",
                    "--checkpoint",
                    cp,
                    "--output",
                    log.to_str().unwrap(),
                ],
            ]
            .concat(),
        );
        let events = std::fs::read_to_string(&log).unwrap();
        let last: Value = serde_json::from_str(events.lines().last().unwrap()).unwrap();
        assert_eq!(last["best"], first["best"]);
        assert_eq!(last["method"], first["method"]);
        assert_eq!(last["salt_derivation"], first["salt_derivation"]);
        std::fs::remove_file(log).unwrap();
        let mut snapshot: Value = serde_json::from_slice(&std::fs::read(cp).unwrap()).unwrap();
        let legacy = first["method"] == "create2" && first["salt_derivation"] == "raw";
        assert_eq!(snapshot["version"], if legacy { 1 } else { 2 });
        assert!(
            !run(&["--resume", cp, "--createx", "--attempts", "1"])
                .status
                .success()
        );
        let resumed = json(&["--resume", cp, "--attempts", "47"]);
        let whole = json(&[*args, &["--start", "0xfffffff0", "--attempts", "66"]].concat());
        assert_eq!(first["next_counter"], resumed["start"]);
        for key in [
            "deployer",
            "method",
            "salt_derivation",
            "salt_prefix",
            "proxy_init_code_hash",
            "init_code_hash",
            "caller",
            "chain_id",
            "salt_hash_prefix",
            "next_counter",
        ] {
            assert_eq!(resumed[key], whole[key], "{args:?} {key}");
        }
        for key in ["address", "salt", "effective_salt", "proxy", "counter"] {
            assert_eq!(resumed["best"][key], whole["best"][key], "{args:?} {key}");
        }
        if !legacy {
            let mut incomplete = snapshot.clone();
            incomplete["factory"] = Value::Null;
            incomplete["best"] = Value::Null;
            std::fs::write(cp, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            assert!(!run(&["--resume", cp, "--attempts", "1"]).status.success());
        }
        snapshot["init_code_hash"] = Value::String("de".repeat(32));
        std::fs::write(cp, serde_json::to_vec(&snapshot).unwrap()).unwrap();
        assert!(!run(&["--resume", cp, "--attempts", "1"]).status.success());
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn optimiser_preserves_ranges_and_json() {
    let args = [
        "--benchmark",
        "--attempts",
        "131073",
        "--start",
        "4294967293",
    ];
    let fixed = json(&args);
    assert!(fixed.get("optimiser").is_none());
    for flag in ["--optimise", "--optimize", "--optimise-once"] {
        let tuned = json(
            &[
                &args[..],
                &[
                    flag,
                    "--optimise-profile",
                    "background",
                    "--max-gpu-load",
                    "80",
                ],
            ]
            .concat(),
        );
        for field in ["attempts", "next_counter", "best", "reason"] {
            assert_eq!(fixed[field], tuned[field]);
        }
        assert_eq!(tuned["optimiser"]["current"]["workers"], 1);
        assert_eq!(tuned["optimiser"]["current"]["depth"], 1);
    }
    for args in [
        ["--max-threads", "4"],
        ["--max-cpu-load", "0"],
        ["--max-gpu-load", "101"],
        ["--optimise", "--optimise-once"],
    ] {
        assert!(
            !run(&[&["--benchmark", "--attempts", "1"][..], &args].concat())
                .status
                .success()
        );
    }
}
