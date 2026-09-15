use matcha_eval::{
    AdapterCapabilities, AdapterDescriptor, ConversionMode, EngineRequest, ProtocolError,
    ScoreOrder, ScoreStage,
};

fn classical_only_capabilities() -> AdapterCapabilities {
    AdapterCapabilities {
        full_text_n_best: true,
        segment_candidates: false,
        boundaries: true,
        left_context: false,
        learning: false,
        prediction: false,
        scores: true,
    }
}

fn valid_request() -> EngineRequest {
    EngineRequest {
        case_id: "case-1".into(),
        request_id: "request-1".into(),
        mode: ConversionMode::Classical,
        reading: "にほんご".into(),
        left_context: None,
        candidate_limit: 5,
        deadline_ms: 50,
    }
}

#[test]
fn request_and_descriptor_round_trip_through_json() {
    let request = EngineRequest {
        mode: ConversionMode::Prediction,
        left_context: Some("Linuxで".into()),
        ..valid_request()
    };
    let descriptor = AdapterDescriptor {
        engine_id: "example-engine".into(),
        build_id: "git:0123456789abcdef".into(),
        capabilities: AdapterCapabilities {
            left_context: true,
            prediction: true,
            ..classical_only_capabilities()
        },
        score_order: ScoreOrder::LowerIsBetter,
        score_stage: ScoreStage::FinalRanking,
    };

    let request_json = serde_json::to_string(&request).expect("request should serialize");
    assert!(request_json.contains(r#""mode":"prediction""#));
    assert_eq!(
        serde_json::from_str::<EngineRequest>(&request_json).expect("request should deserialize"),
        request
    );

    let descriptor_json = serde_json::to_string(&descriptor).expect("descriptor should serialize");
    assert!(descriptor_json.contains(r#""score_order":"lower-is-better""#));
    assert!(descriptor_json.contains(r#""score_stage":"final-ranking""#));
    assert_eq!(
        serde_json::from_str::<AdapterDescriptor>(&descriptor_json)
            .expect("descriptor should deserialize"),
        descriptor
    );
}

#[test]
fn valid_classical_request_is_accepted() {
    assert_eq!(
        valid_request().validate(&classical_only_capabilities()),
        Ok(())
    );
}

#[test]
fn empty_identifiers_and_reading_are_rejected() {
    for (request, expected) in [
        (
            EngineRequest {
                case_id: "  ".into(),
                ..valid_request()
            },
            ProtocolError::EmptyCaseId,
        ),
        (
            EngineRequest {
                request_id: String::new(),
                ..valid_request()
            },
            ProtocolError::EmptyRequestId,
        ),
        (
            EngineRequest {
                reading: "\t".into(),
                ..valid_request()
            },
            ProtocolError::EmptyReading,
        ),
    ] {
        assert_eq!(
            request.validate(&classical_only_capabilities()),
            Err(expected)
        );
    }
}

#[test]
fn zero_candidate_limit_is_rejected() {
    let request = EngineRequest {
        candidate_limit: 0,
        ..valid_request()
    };

    assert_eq!(
        request.validate(&classical_only_capabilities()),
        Err(ProtocolError::ZeroCandidateLimit)
    );
}

#[test]
fn unsupported_context_and_prediction_are_rejected() {
    let with_context = EngineRequest {
        left_context: Some("直前の文脈".into()),
        ..valid_request()
    };
    assert_eq!(
        with_context.validate(&classical_only_capabilities()),
        Err(ProtocolError::LeftContextUnsupported)
    );

    let prediction = EngineRequest {
        mode: ConversionMode::Prediction,
        ..valid_request()
    };
    assert_eq!(
        prediction.validate(&classical_only_capabilities()),
        Err(ProtocolError::PredictionUnsupported)
    );
}
