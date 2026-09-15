use std::fs;

use matcha_eval::{
    ReleaseArtifactInput, ReleaseCheckOperator, ReleaseGateCheck, ReleaseGateInput,
    ReleaseGateStatus, ReleasePlan, build_release_manifest, sha256_file,
};
use tempfile::tempdir;

fn plan(expected_sha256: String, gates: Vec<ReleaseGateInput>) -> ReleasePlan {
    ReleasePlan {
        schema_version: 1,
        candidate_id: "matcha-candidate-1".to_owned(),
        current_release_id: "system-fcitx5-mozc".to_owned(),
        rollback_release_id: "system-fcitx5-mozc".to_owned(),
        artifacts: vec![ReleaseArtifactInput {
            id: "baseline".to_owned(),
            path: "evidence/baseline.json".to_owned(),
            expected_sha256,
        }],
        gates,
    }
}

fn gate(id: &str, expected: bool) -> ReleaseGateInput {
    ReleaseGateInput {
        id: id.to_owned(),
        unmeasured: false,
        checks: vec![ReleaseGateCheck {
            artifact_id: "baseline".to_owned(),
            json_pointer: "/pass".to_owned(),
            operator: ReleaseCheckOperator::Equals,
            expected: serde_json::json!(expected),
        }],
    }
}

fn unmeasured_gate(id: &str) -> ReleaseGateInput {
    ReleaseGateInput {
        id: id.to_owned(),
        unmeasured: true,
        checks: vec![],
    }
}

#[test]
fn promotes_only_when_every_required_gate_passes() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("evidence")).unwrap();
    let artifact = root.path().join("evidence/baseline.json");
    fs::write(&artifact, b"{\"pass\":true}\n").unwrap();
    let hash = sha256_file(&artifact).unwrap();

    let passing = build_release_manifest(
        &plan(
            hash.clone(),
            vec![gate("quality", true), gate("latency", true)],
        ),
        root.path(),
    )
    .unwrap();
    assert!(passing.promotable);
    assert!(passing.blocking_gates.is_empty());
    assert_eq!(passing.rollback_release_id, "system-fcitx5-mozc");

    let failed = build_release_manifest(
        &plan(
            hash.clone(),
            vec![gate("quality", true), gate("wayland", false)],
        ),
        root.path(),
    )
    .unwrap();
    assert!(!failed.promotable);
    assert_eq!(failed.gates[1].status, ReleaseGateStatus::Fail);
    assert_eq!(failed.blocking_gates, vec!["wayland"]);

    let unmeasured = build_release_manifest(
        &plan(
            hash,
            vec![gate("quality", true), unmeasured_gate("wayland")],
        ),
        root.path(),
    )
    .unwrap();
    assert!(!unmeasured.promotable);
    assert_eq!(unmeasured.gates[1].status, ReleaseGateStatus::Unmeasured);
}

#[test]
fn verifies_evidence_hashes_and_keeps_relative_paths() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("evidence")).unwrap();
    let artifact = root.path().join("evidence/baseline.json");
    fs::write(&artifact, b"{\"pass\":true}\n").unwrap();
    let hash = sha256_file(&artifact).unwrap();

    let manifest = build_release_manifest(
        &plan(hash.clone(), vec![gate("quality", true)]),
        root.path(),
    )
    .unwrap();
    assert_eq!(manifest.artifacts[0].path, "evidence/baseline.json");
    assert_eq!(manifest.artifacts[0].sha256, hash);

    let error = build_release_manifest(
        &plan("0".repeat(64), vec![gate("quality", true)]),
        root.path(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("hash mismatch"));
}

#[test]
fn rejects_duplicate_ids_and_unknown_evidence() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("evidence")).unwrap();
    let artifact = root.path().join("evidence/baseline.json");
    fs::write(&artifact, b"{\"pass\":true}\n").unwrap();
    let hash = sha256_file(&artifact).unwrap();

    let duplicate = plan(
        hash.clone(),
        vec![gate("quality", true), gate("quality", true)],
    );
    assert!(
        build_release_manifest(&duplicate, root.path())
            .unwrap_err()
            .to_string()
            .contains("duplicate gate")
    );

    let mut unknown = gate("quality", true);
    unknown.checks[0].artifact_id = "missing".to_owned();
    assert!(
        build_release_manifest(&plan(hash, vec![unknown]), root.path())
            .unwrap_err()
            .to_string()
            .contains("unknown evidence")
    );
}
