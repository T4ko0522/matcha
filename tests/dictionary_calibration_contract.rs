use matcha_eval::{
    CalibrationError, CalibrationExample, CalibrationSplit, evaluate_calibration,
    fit_cost_calibration,
};

fn example(
    family_id: &str,
    split: CalibrationSplit,
    source_cost: i32,
    target_value: f32,
) -> CalibrationExample {
    CalibrationExample {
        family_id: family_id.to_owned(),
        split,
        source_cost,
        target_value,
    }
}

#[test]
fn pava_merges_violations_aggregates_ties_and_interpolates_between_knots() {
    let examples = vec![
        example("a", CalibrationSplit::Train, 0, -10.0),
        example("b", CalibrationSplit::Train, -10, -20.0),
        example("c", CalibrationSplit::Train, -20, -5.0),
        example("d", CalibrationSplit::Train, -20, -3.0),
    ];

    let model = fit_cost_calibration(&examples).expect("valid examples should fit");

    assert_eq!(model.support_min_x, 0);
    assert_eq!(model.support_max_x, 20);
    assert_eq!(model.knots.len(), 3);
    assert_eq!(model.knots[0].x, 0);
    assert_eq!(model.knots[0].value.to_bits(), (-15.0_f64).to_bits());
    assert_eq!(model.knots[1].x, 10);
    assert_eq!(model.knots[1].value.to_bits(), (-15.0_f64).to_bits());
    assert_eq!(model.knots[2].x, 20);
    assert_eq!(model.knots[2].value.to_bits(), (-4.0_f64).to_bits());
    assert_eq!(model.predict(-15).unwrap(), Some(-9.5));
}

#[test]
fn prediction_holds_out_costs_outside_the_train_support() {
    let model = fit_cost_calibration(&[
        example("a", CalibrationSplit::Train, 0, -10.0),
        example("b", CalibrationSplit::Train, -10, -2.0),
    ])
    .unwrap();

    assert_eq!(model.predict(1).unwrap(), None);
    assert_eq!(model.predict(-11).unwrap(), None);
    assert_eq!(model.predict(0).unwrap(), Some(-10.0));
    assert_eq!(model.predict(-10).unwrap(), Some(-2.0));
}

#[test]
fn fitting_rejects_invalid_target_values_and_family_split_leakage() {
    for target in [0.1_f32, f32::NAN, f32::INFINITY] {
        let error = fit_cost_calibration(&[example("invalid", CalibrationSplit::Train, 1, target)])
            .expect_err("positive and non-finite target values must be rejected");
        assert!(matches!(error, CalibrationError::InvalidTarget { .. }));
    }

    let leakage = fit_cost_calibration(&[
        example("same-family", CalibrationSplit::Train, 0, -4.0),
        example("same-family", CalibrationSplit::Dev, 0, -4.0),
    ])
    .expect_err("a family must belong to exactly one split");
    assert!(matches!(
        leakage,
        CalibrationError::FamilySplitLeakage { .. }
    ));
}

#[test]
fn fitting_is_independent_of_input_order_including_its_provenance_hash() {
    let forward = vec![
        example("z", CalibrationSplit::Test, -5, -7.0),
        example("b", CalibrationSplit::Train, -10, -4.0),
        example("a", CalibrationSplit::Train, -10, -8.0),
        example("c", CalibrationSplit::Train, 0, -12.0),
        example("y", CalibrationSplit::Dev, -5, -6.0),
    ];
    let mut reverse = forward.clone();
    reverse.reverse();

    let first = fit_cost_calibration(&forward).unwrap();
    let second = fit_cost_calibration(&reverse).unwrap();

    assert_eq!(first, second);
    assert_eq!(first.input_sha256.len(), 64);
    assert!(first.split_specification.family_disjoint);
    assert_eq!(first.split_specification.fit_split, CalibrationSplit::Train);
}

#[test]
fn evaluation_reports_model_and_train_mean_baseline_by_holdout_split() {
    let examples = vec![
        example("train-a", CalibrationSplit::Train, 0, -10.0),
        example("train-b", CalibrationSplit::Train, -10, 0.0),
        example("dev-a", CalibrationSplit::Dev, -5, -4.0),
        example("dev-b", CalibrationSplit::Dev, -20, -2.0),
        example("test-a", CalibrationSplit::Test, -10, 0.0),
    ];
    let model = fit_cost_calibration(&examples).unwrap();

    let report = evaluate_calibration(&model, &examples).unwrap();

    assert_eq!(report.dev.model.sample_count, 2);
    assert_eq!(report.dev.model.predicted_count, 1);
    assert_eq!(
        report.dev.model.out_of_support_rate.to_bits(),
        0.5_f64.to_bits()
    );
    assert_eq!(report.dev.model.mae, Some(1.0));
    assert_eq!(report.dev.model.rmse, Some(1.0));
    assert_eq!(report.dev.model.median_absolute_error, Some(1.0));
    assert_eq!(report.dev.model.p95_absolute_error, Some(1.0));
    assert_eq!(report.dev.model.signed_mean_error, Some(-1.0));
    assert_eq!(report.dev.train_mean_baseline.predicted_count, 2);
    assert_eq!(
        report.dev.train_mean_baseline.out_of_support_rate.to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(report.dev.train_mean_baseline.mae, Some(2.0));
    assert_eq!(report.test.model.mae, Some(0.0));
    assert_eq!(report.test.train_mean_baseline.mae, Some(5.0));
}
