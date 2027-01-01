//! 用版本化样本约束最小工作区。此处只校验仓库自带文件，不读取用户目录。
use serde_yaml_ng::Value;
use wingapi_domain::Operation;

fn resource(text: &str, kind: &str) -> Value {
    let doc: Value = serde_yaml_ng::from_str(text).unwrap();
    assert_eq!(doc["format"], 1);
    assert_eq!(doc["kind"], kind);
    assert!(!doc["id"].as_str().unwrap().is_empty());
    doc
}

#[test]
fn references_and_migration_match() {
    let project = resource(include_str!("../../../fixtures/v1/wingapi.yaml"), "Project");
    let editions = resource(
        include_str!("../../../fixtures/v1/services/library/editions.yaml"),
        "Operation",
    );
    let profile = resource(
        include_str!("../../../fixtures/v1/services/library/profile.yaml"),
        "Operation",
    );
    let case = resource(
        include_str!("../../../fixtures/v1/cases/editions-ok.yaml"),
        "Case",
    );
    let model: serde_json::Value = serde_json::from_str(include_str!(
        "../../../fixtures/v1/models/editions.json"
    ))
    .unwrap();

    assert_eq!(project["minWriter"], "0.1.0");
    assert_ne!(editions["id"], profile["id"]);
    assert_eq!(case["operationRef"], editions["id"]);
    assert_eq!(case["query"][0]["value"], "10001");
    assert_eq!(
        case["assert"][0]["equals"],
        editions["responses"][0]["status"]
    );
    assert_eq!(model["kind"], "Model");
    assert_eq!(model["format"], 1);
    assert_eq!(
        editions["responses"][0]["modelRef"].as_str(),
        model["id"].as_str()
    );
    let mut operations = Vec::new();
    for op in [&editions, &profile] {
        assert_eq!(op["service"], project["services"][0]["id"]);
        assert_eq!(op["protocol"], project["services"][0]["protocol"]);
        operations.push(Operation {
            name: op["name"].as_str().unwrap().into(),
            method: op["request"]["method"].as_str().unwrap().into(),
            path: op["request"]["path"].as_str().unwrap().into(),
        });
    }
    assert_eq!(operations, wingapi_workspace::verify().unwrap());
}
