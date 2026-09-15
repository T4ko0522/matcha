use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use matcha_eval::{
    BenchmarkCase, ConversionMode, DataQuality, Dataset, ProcessAdapterConfig, ResponseStatus,
    run_process_adapter,
};
use serde_json::Value;
use tempfile::TempDir;

const FIXTURE_SCRIPT: &str = r#"#!/bin/sh
set -eu

marker="$1"
log="$2"
mode="$3"

if [ "$mode" = "descriptor-delay" ]; then
    sleep 0.2
fi

if [ -e "$marker" ]; then
    generation=2
else
    : > "$marker"
    generation=1
fi

printf '%s\n' '{"engine_id":"fixture-engine","build_id":"fixture-build","capabilities":{"full_text_n_best":true,"segment_candidates":false,"boundaries":false,"left_context":true,"learning":false,"prediction":false,"scores":false},"score_order":"unspecified","score_stage":"final-ranking"}'

while IFS= read -r request; do
    printf '%s\n' "$request" >> "$log"

    if [ "$mode" = "mismatch" ]; then
        printf '%s\n' '{"case_id":"wrong-case","request_id":"wrong-request","status":"success","candidates":[],"truncated":false,"error":null,"duration_ns":1000000}'
        continue
    fi

    if [ "$mode" = "timeout-restart" ] && [ "$generation" = 1 ]; then
        sleep 0.2
    fi

    case_id=$(printf '%s' "$request" | sed -n 's/.*"case_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
    request_id=$(printf '%s' "$request" | sed -n 's/.*"request_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
    case "$case_id" in
        case-1) text='今日は晴れる' ;;
        case-2) text='日本語入力' ;;
        case-3) text='技術用語' ;;
        *) text="$case_id" ;;
    esac
    printf '{"case_id":"%s","request_id":"%s","status":"success","candidates":[{"text":"%s","unit":"full-text","score":null,"boundaries":null,"source":"fixture"}],"truncated":false,"error":null,"duration_ns":1000000}\n' "$case_id" "$request_id" "$text"
done
"#;

fn valid_case(
    id: &str,
    reading: &str,
    expected: &str,
    left_context: Option<&str>,
) -> BenchmarkCase {
    BenchmarkCase {
        id: id.to_owned(),
        reading: reading.to_owned(),
        left_context: left_context.map(str::to_owned),
        expected: vec![expected.to_owned()],
        categories: vec!["fixture".to_owned()],
        quality: DataQuality::Gold,
        split: "test".to_owned(),
        source: "runner-contract".to_owned(),
        document_id: None,
        entity_id: None,
        gold_boundaries: None,
    }
}

fn fixture() -> (TempDir, PathBuf, PathBuf, PathBuf) {
    let directory = tempfile::tempdir().expect("temporary directory should be created");
    let executable = directory.path().join("persistent-adapter.sh");
    let marker = directory.path().join("session.marker");
    let log = directory.path().join("requests.jsonl");
    fs::write(&executable, FIXTURE_SCRIPT).expect("fixture script should be written");
    let mut permissions = fs::metadata(&executable)
        .expect("fixture script metadata should be available")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&executable, permissions).expect("fixture should be executable");
    (directory, executable, marker, log)
}

fn config(executable: &Path, marker: &Path, log: &Path, mode: &str) -> ProcessAdapterConfig {
    ProcessAdapterConfig {
        executable: executable.to_path_buf(),
        arguments: vec![
            marker.display().to_string(),
            log.display().to_string(),
            mode.to_owned(),
        ],
        candidate_limit: 3,
        deadline: Duration::from_millis(50),
        mode: ConversionMode::Classical,
        use_context: false,
        warmup_reading: None,
    }
}

#[test]
fn persistent_adapter_preserves_dataset_order_and_request_identity() {
    let (_directory, executable, marker, log) = fixture();
    let dataset = Dataset::new(vec![
        valid_case("case-1", "きょうははれる", "今日は晴れる", None),
        valid_case("case-2", "にほんごにゅうりょく", "日本語入力", None),
        valid_case("case-3", "ぎじゅつようご", "技術用語", None),
    ])
    .expect("fixture dataset should be valid");

    let run = run_process_adapter(&dataset, &config(&executable, &marker, &log, "normal"))
        .expect("persistent adapter should complete");

    assert_eq!(run.descriptor.engine_id, "fixture-engine");
    assert_eq!(
        run.responses
            .iter()
            .map(|response| response.case_id.as_str())
            .collect::<Vec<_>>(),
        ["case-1", "case-2", "case-3"]
    );

    let requests = fs::read_to_string(log)
        .expect("fixture should record requests")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("request should be JSON"))
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 3);
    for (request, response) in requests.iter().zip(&run.responses) {
        assert_eq!(
            request.get("case_id").and_then(Value::as_str),
            Some(response.case_id.as_str())
        );
        assert_eq!(
            request.get("request_id").and_then(Value::as_str),
            Some(response.request_id.as_str())
        );
        assert!(!response.request_id.is_empty());
    }
}

#[test]
fn disabled_context_is_not_forwarded_to_the_adapter() {
    let (_directory, executable, marker, log) = fixture();
    let dataset = Dataset::new(vec![valid_case(
        "case-1",
        "きょうははれる",
        "今日は晴れる",
        Some("直前の文脈"),
    )])
    .expect("fixture dataset should be valid");

    run_process_adapter(&dataset, &config(&executable, &marker, &log, "normal"))
        .expect("context-disabled request should complete");

    let request = fs::read_to_string(log)
        .expect("fixture should record the request")
        .lines()
        .next()
        .map(|line| serde_json::from_str::<Value>(line).expect("request should be JSON"))
        .expect("one request should be recorded");
    assert!(
        request.get("left_context").is_none_or(Value::is_null),
        "disabled context must not carry user context: {request}"
    );
}

#[test]
fn mismatched_case_or_request_identity_is_rejected() {
    let (_directory, executable, marker, log) = fixture();
    let dataset = Dataset::new(vec![valid_case(
        "case-1",
        "きょうははれる",
        "今日は晴れる",
        None,
    )])
    .expect("fixture dataset should be valid");

    let result = run_process_adapter(&dataset, &config(&executable, &marker, &log, "mismatch"));

    assert!(
        result.is_err(),
        "response identity mismatch must be rejected"
    );
}

#[test]
fn timeout_is_recorded_and_the_next_case_uses_a_restarted_session() {
    let (_directory, executable, marker, log) = fixture();
    let dataset = Dataset::new(vec![
        valid_case("case-1", "きょうははれる", "今日は晴れる", None),
        valid_case("case-2", "にほんごにゅうりょく", "日本語入力", None),
    ])
    .expect("fixture dataset should be valid");

    let run = run_process_adapter(
        &dataset,
        &config(&executable, &marker, &log, "timeout-restart"),
    )
    .expect("runner should recover after a timed-out session");

    assert_eq!(run.responses.len(), 2);
    assert_eq!(run.responses[0].case_id, "case-1");
    assert_eq!(run.responses[0].status, ResponseStatus::Timeout);
    assert_eq!(run.responses[1].case_id, "case-2");
    assert_eq!(run.responses[1].status, ResponseStatus::Success);
    assert_eq!(run.responses[1].candidates[0].text, "日本語入力");

    let request_count = fs::read_to_string(log)
        .expect("fixture should record both session requests")
        .lines()
        .count();
    assert_eq!(request_count, 2);
}

#[test]
fn adapter_startup_has_a_separate_deadline_from_conversion() {
    let (_directory, executable, marker, log) = fixture();
    let dataset = Dataset::new(vec![valid_case(
        "case-1",
        "きょうははれる",
        "今日は晴れる",
        None,
    )])
    .expect("fixture dataset should be valid");

    let run = run_process_adapter(
        &dataset,
        &config(&executable, &marker, &log, "descriptor-delay"),
    )
    .expect("slow process startup must not consume the conversion deadline");

    assert_eq!(run.responses[0].status, ResponseStatus::Success);
}

#[test]
fn warmup_runs_in_the_measured_adapter_session_and_is_not_returned() {
    let (_directory, executable, marker, log) = fixture();
    let dataset = Dataset::new(vec![valid_case(
        "case-1",
        "きょうははれる",
        "今日は晴れる",
        None,
    )])
    .expect("fixture dataset should be valid");
    let mut configuration = config(&executable, &marker, &log, "normal");
    configuration.warmup_reading = Some("にほんごにゅうりょく".to_owned());

    let run = run_process_adapter(&dataset, &configuration)
        .expect("warmup and measured request should complete");

    assert_eq!(run.responses.len(), 1);
    let requests = fs::read_to_string(log)
        .expect("fixture should record warmup and measured requests")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("request should be JSON"))
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["case_id"], "__warmup__");
    assert_eq!(requests[1]["case_id"], "case-1");
}
