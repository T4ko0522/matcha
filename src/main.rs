use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use matcha_eval::{
    AzooKeyDictionaryEntry, AzooKeyImportManifest, CalibrationDatasetConfig, ConversionMode,
    EvaluationRun, MappingConfig, MozcDictionaryEntry, MozcImportManifest, ProcessAdapterConfig,
    ReleasePlan, SelectiveArtifact, SelectiveArtifactInputs, SelectiveConfig,
    build_release_manifest, evaluate_selective_zenzai, import_ajimee,
    import_azookey_dictionary_directory, import_mozc_dictionary_directory, load_case_metrics_jsonl,
    load_dataset_jsonl, load_jsonl_records, paired_top1_delta, rebuild_azookey_dictionary,
    run_evaluation, run_process_adapter, sha256_file, train_cost_calibration, train_mozc_mapping,
    verify_ajimee_source_hash, write_adapter_run, write_ajimee_artifacts,
    write_cost_calibration_artifacts, write_json_atomic,
};

#[derive(Debug, Parser)]
#[command(
    name = "matcha",
    about = "Reproducible Japanese IME evaluation tooling"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum CliConversionMode {
    Classical,
    Prediction,
}

impl From<CliConversionMode> for ConversionMode {
    fn from(value: CliConversionMode) -> Self {
        match value {
            CliConversionMode::Classical => Self::Classical,
            CliConversionMode::Prediction => Self::Prediction,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validates the normalized benchmark dataset contract.
    ValidateDataset {
        #[arg(long)]
        dataset: PathBuf,
    },
    /// Evaluates pre-recorded engine responses and writes reproducible artifacts.
    Evaluate {
        #[arg(long)]
        dataset: PathBuf,
        #[arg(long)]
        responses: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        engine_id: String,
        #[arg(long)]
        engine_build_id: String,
        #[arg(long, default_value_t = 5)]
        candidate_limit: usize,
    },
    /// Normalizes a pinned AJIMEE-Bench source and preserves provenance.
    ImportAjimee {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        repository: String,
        #[arg(long)]
        revision: String,
        #[arg(long)]
        expected_sha256: String,
    },
    /// Runs a persistent JSONL adapter against every dataset case.
    RunAdapter {
        #[arg(long)]
        dataset: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        adapter: PathBuf,
        #[arg(long = "adapter-arg", allow_hyphen_values = true)]
        adapter_arguments: Vec<String>,
        #[arg(long, default_value_t = 5)]
        candidate_limit: usize,
        #[arg(long, default_value_t = 100)]
        deadline_ms: u64,
        #[arg(long, value_enum, default_value_t = CliConversionMode::Classical)]
        mode: CliConversionMode,
        #[arg(long)]
        use_context: bool,
        #[arg(long)]
        warmup_reading: Option<String>,
    },
    /// Compares Top-1 results for the same cases with a paired bootstrap.
    Compare {
        #[arg(long)]
        baseline_case_metrics: PathBuf,
        #[arg(long)]
        candidate_case_metrics: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Normalizes pinned Mozc dictionary shards while preserving source metadata.
    ImportMozcDictionary {
        #[arg(long)]
        input_dir: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        source_revision: String,
        #[arg(long)]
        expected_id_def_sha256: String,
    },
    /// Reads every azooKey standard loudstxt3 shard without changing entries.
    ImportAzooKeyDictionary {
        #[arg(long)]
        input_dir: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
    },
    /// Rebuilds a complete azooKey Dictionary from imported entries.
    #[command(name = "rebuild-azookey-dictionary")]
    RebuildAzooKeyDictionary {
        #[arg(long)]
        imported_dir: PathBuf,
        #[arg(long)]
        standard_dictionary_dir: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
    },
    /// Learns Mozc left/right ID to azooKey CID/MID rules from protected overlaps.
    TrainMozcMapping {
        #[arg(long)]
        mozc_dir: PathBuf,
        #[arg(long)]
        azookey_dir: PathBuf,
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Fits and evaluates cost calibration from exact dictionary overlaps.
    TrainCostCalibration {
        #[arg(long)]
        mozc_dir: PathBuf,
        #[arg(long)]
        azookey_dir: PathBuf,
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
    },
    /// Selects a cheap synchronous Zenzai trigger on dev and evaluates it once on test.
    EvaluateSelectiveZenzai {
        #[arg(long)]
        dataset: PathBuf,
        #[arg(long)]
        classical_case_metrics: PathBuf,
        #[arg(long)]
        ai_case_metrics: PathBuf,
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Verifies pinned evidence and creates a release promotion decision.
    BuildReleaseManifest {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        project_root: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Command::ValidateDataset { dataset } => {
            let dataset = load_dataset_jsonl(dataset)?;
            println!("validated {} cases", dataset.cases().len());
        }
        Command::Evaluate {
            dataset,
            responses,
            output_dir,
            engine_id,
            engine_build_id,
            candidate_limit,
        } => {
            let loaded = load_dataset_jsonl(&dataset)?;
            let artifacts = run_evaluation(
                &loaded,
                &EvaluationRun {
                    dataset_path: &dataset,
                    responses_path: &responses,
                    output_directory: &output_dir,
                    engine_id: &engine_id,
                    engine_build_id: &engine_build_id,
                    candidate_limit,
                },
            )?;
            println!(
                "evaluated {} cases: top1={:.6} recall@{}={:.6}",
                artifacts.summary.sample_count,
                artifacts.summary.top1_rate.unwrap_or(0.0),
                candidate_limit,
                artifacts.summary.recall_at_k_rate.unwrap_or(0.0)
            );
        }
        Command::ImportAjimee {
            input,
            output_dir,
            repository,
            revision,
            expected_sha256,
        } => {
            let imported = import_ajimee(input, &repository, &revision)?;
            verify_ajimee_source_hash(&imported.source, &expected_sha256)?;
            write_ajimee_artifacts(&output_dir, &imported)?;
            println!(
                "imported {} AJIMEE cases into {}",
                imported.dataset.cases().len(),
                output_dir.display()
            );
        }
        Command::RunAdapter {
            dataset,
            output_dir,
            adapter,
            adapter_arguments,
            candidate_limit,
            deadline_ms,
            mode,
            use_context,
            warmup_reading,
        } => {
            let loaded = load_dataset_jsonl(&dataset)?;
            let config = ProcessAdapterConfig {
                executable: adapter,
                arguments: adapter_arguments,
                candidate_limit,
                deadline: Duration::from_millis(deadline_ms),
                mode: mode.into(),
                use_context,
                warmup_reading,
            };
            let run = run_process_adapter(&loaded, &config)?;
            write_adapter_run(&output_dir, &dataset, &config, &run)?;
            println!(
                "ran {} on {} cases; artifacts: {}",
                run.descriptor.engine_id,
                run.responses.len(),
                output_dir.display()
            );
        }
        Command::Compare {
            baseline_case_metrics,
            candidate_case_metrics,
            output,
        } => {
            let baseline = load_case_metrics_jsonl(baseline_case_metrics)?;
            let candidate = load_case_metrics_jsonl(candidate_case_metrics)?;
            let comparison = paired_top1_delta(&baseline, &candidate)?;
            write_json_atomic(output, &comparison)?;
            println!(
                "compared {} paired cases: top1 delta={:.6}",
                comparison.paired_count, comparison.delta
            );
        }
        Command::ImportMozcDictionary {
            input_dir,
            output_dir,
            source_revision,
            expected_id_def_sha256,
        } => {
            let manifest = import_mozc_dictionary_directory(
                input_dir,
                &output_dir,
                &source_revision,
                &expected_id_def_sha256,
            )?;
            println!(
                "imported {} Mozc entries into {}",
                manifest.total_entry_count,
                output_dir.display()
            );
        }
        Command::ImportAzooKeyDictionary {
            input_dir,
            output_dir,
        } => {
            let manifest = import_azookey_dictionary_directory(input_dir, &output_dir)?;
            println!(
                "imported {} azooKey entries into {}",
                manifest.total_entry_count,
                output_dir.display()
            );
        }
        Command::RebuildAzooKeyDictionary {
            imported_dir,
            standard_dictionary_dir,
            output_dir,
        } => {
            let entries = load_azookey_import(&imported_dir)?;
            let manifest =
                rebuild_azookey_dictionary(&entries, standard_dictionary_dir, &output_dir)?;
            println!(
                "rebuilt {} entries into {} files at {}; identical={}, changed={}, added={}, removed={}",
                manifest.entry_count,
                manifest.files.len(),
                output_dir.display(),
                manifest.comparison.identical_file_count,
                manifest.comparison.changed_file_count,
                manifest.comparison.added_file_count,
                manifest.comparison.removed_file_count
            );
        }
        Command::TrainMozcMapping {
            mozc_dir,
            azookey_dir,
            config,
            output,
        } => {
            let source = load_mozc_import(&mozc_dir)?;
            let standard = load_azookey_import(&azookey_dir)?;
            let config: MappingConfig = serde_json::from_slice(&fs::read(config)?)?;
            let model = train_mozc_mapping(&source, &standard, config)?;
            write_json_atomic(&output, &model)?;
            println!(
                "trained mapping from {} teachers: dev accuracy={:.6}, coverage={:.6}; test accuracy={:.6}, coverage={:.6}",
                model.metrics.teacher_pair_count,
                model.metrics.dev.accuracy.unwrap_or(0.0),
                model.metrics.dev.coverage,
                model.metrics.test.accuracy.unwrap_or(0.0),
                model.metrics.test.coverage
            );
            println!(
                "mapping diagnostics: cid={:?}, mid={:?}, joint={:?}",
                model.diagnostics.cid_pair.decision,
                model.diagnostics.mid.decision,
                model.diagnostics.joint.decision
            );
        }
        Command::TrainCostCalibration {
            mozc_dir,
            azookey_dir,
            config,
            output_dir,
        } => {
            let source = load_mozc_import(&mozc_dir)?;
            let target = load_azookey_import(&azookey_dir)?;
            let config: CalibrationDatasetConfig = serde_json::from_slice(&fs::read(config)?)?;
            let artifacts = train_cost_calibration(&source, &target, config)?;
            write_cost_calibration_artifacts(&output_dir, &artifacts)?;
            println!(
                "trained cost calibration from {} teachers: gate={:?}; dev mae={:.6}, rmse={:.6}, out-of-support={:.6}",
                artifacts.dataset.summary.teacher_pair_count,
                artifacts.summary.gate.decision,
                artifacts.evaluation.dev.model.mae.unwrap_or(0.0),
                artifacts.evaluation.dev.model.rmse.unwrap_or(0.0),
                artifacts.evaluation.dev.model.out_of_support_rate
            );
        }
        Command::EvaluateSelectiveZenzai {
            dataset,
            classical_case_metrics,
            ai_case_metrics,
            config,
            output,
        } => {
            let loaded = load_dataset_jsonl(&dataset)?;
            let classical = load_case_metrics_jsonl(&classical_case_metrics)?;
            let ai = load_case_metrics_jsonl(&ai_case_metrics)?;
            let selective_config: SelectiveConfig = serde_json::from_slice(&fs::read(&config)?)?;
            let evaluation =
                evaluate_selective_zenzai(loaded.cases(), &classical, &ai, &selective_config)?;
            let artifact = SelectiveArtifact {
                schema_version: 1,
                inputs: SelectiveArtifactInputs {
                    dataset_sha256: sha256_file(&dataset)?,
                    classical_case_metrics_sha256: sha256_file(&classical_case_metrics)?,
                    ai_case_metrics_sha256: sha256_file(&ai_case_metrics)?,
                    config_sha256: sha256_file(&config)?,
                },
                config: selective_config,
                evaluation,
            };
            write_json_atomic(&output, &artifact)?;
            println!(
                "evaluated selective Zenzai: test top1={:.6}, AI call rate={:.6}, gate={:?}",
                artifact.evaluation.test.combined.top1_rate,
                artifact.evaluation.test.combined.ai_call_rate,
                artifact.evaluation.gate
            );
        }
        Command::BuildReleaseManifest {
            plan,
            project_root,
            output,
        } => {
            let plan: ReleasePlan = serde_json::from_slice(&fs::read(plan)?)?;
            let manifest = build_release_manifest(&plan, project_root)?;
            write_json_atomic(&output, &manifest)?;
            println!(
                "built release manifest for {}: promotable={}, blocking_gates={}",
                manifest.candidate_id,
                manifest.promotable,
                manifest.blocking_gates.join(",")
            );
        }
    }
    Ok(())
}

fn load_mozc_import(
    directory: &Path,
) -> Result<Vec<MozcDictionaryEntry>, Box<dyn std::error::Error>> {
    let manifest: MozcImportManifest =
        serde_json::from_slice(&fs::read(directory.join("manifest.json"))?)?;
    load_manifest_records(
        directory,
        &manifest.shards,
        manifest.total_entry_count,
        |shard| (&shard.output, &shard.output_sha256, shard.entry_count),
    )
}

fn load_azookey_import(
    directory: &Path,
) -> Result<Vec<AzooKeyDictionaryEntry>, Box<dyn std::error::Error>> {
    let manifest: AzooKeyImportManifest =
        serde_json::from_slice(&fs::read(directory.join("manifest.json"))?)?;
    load_manifest_records(
        directory,
        &manifest.shards,
        manifest.total_entry_count,
        |shard| (&shard.output, &shard.output_sha256, shard.entry_count),
    )
}

fn load_manifest_records<T, S>(
    directory: &Path,
    shards: &[S],
    expected_total: usize,
    fields: impl Fn(&S) -> (&str, &str, usize),
) -> Result<Vec<T>, Box<dyn std::error::Error>>
where
    T: serde::de::DeserializeOwned,
{
    let mut records = Vec::with_capacity(expected_total);
    for shard in shards {
        let (output, expected_hash, expected_count) = fields(shard);
        let path = directory.join(output);
        let actual_hash = sha256_file(&path)?;
        if actual_hash != expected_hash {
            return Err(std::io::Error::other(format!(
                "artifact hash mismatch for {}: expected {expected_hash}, got {actual_hash}",
                path.display()
            ))
            .into());
        }
        let shard_records = load_jsonl_records(&path)?;
        if shard_records.len() != expected_count {
            return Err(std::io::Error::other(format!(
                "artifact count mismatch for {}: expected {expected_count}, got {}",
                path.display(),
                shard_records.len()
            ))
            .into());
        }
        records.extend(shard_records);
    }
    if records.len() != expected_total {
        return Err(std::io::Error::other(format!(
            "artifact total mismatch: expected {expected_total}, got {}",
            records.len()
        ))
        .into());
    }
    Ok(records)
}
