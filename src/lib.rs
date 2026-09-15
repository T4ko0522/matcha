#![forbid(unsafe_code)]

mod aggregate;
mod ajimee;
mod artifact;
mod dataset;
mod dictionary;
mod evaluation;
mod metrics;
mod model;
mod protocol;
mod release;
mod runner;
mod selective;

pub use aggregate::{
    AggregateMetrics, ComparisonError, ConfidenceInterval, GateCriteria, GateResult,
    PairedTop1Delta, aggregate_metrics, evaluate_gate, paired_top1_delta,
};
pub use ajimee::{
    AjimeeArtifactManifest, AjimeeError, AjimeeItem, AjimeeProvenanceRecord, AjimeeSourceManifest,
    ImportedAjimee, import_ajimee, verify_ajimee_source_hash, write_ajimee_artifacts,
};
pub use artifact::{
    ArtifactError, load_case_metrics_jsonl, load_dataset_jsonl, load_jsonl_records,
    load_responses_jsonl, sha256_file, write_json_atomic, write_jsonl_atomic,
};
pub use dataset::{Dataset, DatasetError};
pub use dictionary::{
    AzooKeyBuilderError, AzooKeyDictionaryEntry, AzooKeyDictionaryError, AzooKeyDictionaryFiles,
    AzooKeyImportManifest, AzooKeyRebuildManifest, AzooKeyShardManifest, CalibrationDatasetConfig,
    CalibrationDatasetError, CalibrationDatasetSummary, CalibrationError, CalibrationEvaluation,
    CalibrationExample, CalibrationGate, CalibrationGateDecision, CalibrationKnot,
    CalibrationMetrics, CalibrationSplit, CalibrationSplitEvaluation,
    CalibrationSplitSpecification, CalibrationTeacher, CostCalibrationArtifacts,
    CostCalibrationDataset, CostCalibrationModel, CostCalibrationRunSummary, DictionaryImportError,
    MappingApplication, MappingApplicationMetrics, MappingConfig, MappingDecision,
    MappingDecisionReason, MappingDiagnosticDecision, MappingDiagnostics, MappingError,
    MappingEvaluationMetrics, MappingPrediction, MappingRule, MappingSplitConfig,
    MappingTargetDiagnostic, MappingThresholds, MappingTrainingMetrics, MozcDictionaryEntry,
    MozcEntryDecision, MozcImportManifest, MozcMappingModel, MozcPosDefinitions, MozcShardManifest,
    RebuildComparisonSummary, RebuildFileOrigin, RebuildFileRecord, SourceIdPair, TargetCidPair,
    apply_mozc_mapping, build_azookey_dictionary, build_cost_calibration_dataset,
    escape_azookey_identifier, evaluate_calibration, evaluate_calibration_gate,
    fit_cost_calibration, import_azookey_dictionary_directory, import_mozc_dictionary_directory,
    parse_azookey_loudstxt3, parse_mozc_dictionary, parse_mozc_id_definitions,
    rebuild_azookey_dictionary, train_cost_calibration, train_mozc_mapping,
    write_cost_calibration_artifacts,
};
pub use evaluation::{
    EvaluationArtifacts, EvaluationRun, HashedArtifacts, HashedInput, RunError, RunManifest,
    run_evaluation,
};
pub use metrics::{CaseMetrics, EvaluationError, evaluate_case};
pub use model::{
    BenchmarkCase, Candidate, CandidateUnit, DataQuality, EngineResponse, ResponseStatus,
};
pub use protocol::{
    AdapterCapabilities, AdapterDescriptor, ConversionMode, EngineRequest, ProtocolError,
    ScoreOrder, ScoreStage,
};
pub use release::{
    ReleaseArtifactInput, ReleaseCheckOperator, ReleaseError, ReleaseGateCheck, ReleaseGateInput,
    ReleaseGateStatus, ReleaseManifest, ReleasePlan, ResolvedReleaseGate, VerifiedReleaseArtifact,
    build_release_manifest,
};
pub use runner::{
    AdapterRun, AdapterRunError, AdapterRunManifest, ProcessAdapterConfig, run_process_adapter,
    write_adapter_run,
};
pub use selective::{
    OraclePoint, SelectiveArtifact, SelectiveArtifactInputs, SelectiveConfig, SelectiveError,
    SelectiveEvaluation, SelectiveFeature, SelectiveGate, SelectiveMetrics, SelectiveOperator,
    SelectiveRule, SelectiveSplit, SelectiveSplitResult, SelectiveThreshold,
    evaluate_selective_zenzai, selective_split_for_case,
};
