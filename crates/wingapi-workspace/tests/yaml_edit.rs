use serde_json::json;
use std::{fs, path::PathBuf};
use wingapi_domain::api::{Field, id};
use wingapi_workspace::project::{Workspace, read_text};

const MANIFEST: &str = include_str!("../../../fixtures/v1/wingapi.yaml");
const OP: &str = include_str!("../../../fixtures/v1/services/library/editions.yaml");
const CASE: &str = include_str!("../../../fixtures/v1/cases/editions-ok.yaml");
const KEY: &str = "op_library_editions";

struct Project(PathBuf);
impl Project {
    fn new(text: &str) -> Self {
        let dir = std::env::temp_dir().join(id("wingapi_yaml"));
        fs::create_dir_all(dir.join("services/library")).unwrap();
        fs::create_dir(dir.join("cases")).unwrap();
        fs::write(dir.join("wingapi.yaml"), MANIFEST).unwrap();
        fs::write(dir.join("services/library/editions.yaml"), text).unwrap();
        fs::write(dir.join("cases/editions-ok.yaml"), CASE).unwrap();
        Self(dir)
    }
    fn source(&self) -> String {
        read_text(&self.0.join("services/library/editions.yaml")).unwrap()
    }
}
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn autosave_changes_only_the_quoted_path() {
    let src = format!(
        "# 版本\n{}\nx-custom: true\nexamples:\n  - body: '{{ \"ok\": true }}'",
        OP.replace(
            "path: /demo/catalog/editions",
            "path:  '/old'  # 路径"
        )
    )
    .replace('\n', "\r\n");
    let p = Project::new(&src);
    let mut ws = Workspace::open_indexed(&p.0, &p.0.join("cache")).unwrap();
    let mut item = ws.read_item(KEY).unwrap();
    item.request.path = "/new".into();
    let saved = ws.prepare_save(item.clone(), None).unwrap()().unwrap();
    ws.apply_save(saved).unwrap();
    assert_eq!(p.source(), src.replace("'/old'", "'/new'"));
    ws.save(&item).unwrap();
    assert_eq!(p.source(), src.replace("'/old'", "'/new'"));
}

#[test]
fn transaction_preserves_short_forms_and_undo_bytes() {
    let p = Project::new(OP);
    let ws = Workspace::open(&p.0).unwrap();
    let mut m = ws.manifest.clone();
    m.services[0].base_url = "{{other}}".into();
    let mut op = ws.read_item(KEY).unwrap();
    op.request.path = "/v2".into();
    let mut case = ws.read_item("case_editions_ok").unwrap();
    case.assert[0]["equals"] = json!(201);
    let items = [(op.id.clone(), op), (case.id.clone(), case)].into();
    let mut tx = ws.transaction(&m, &items, &Default::default()).unwrap();
    tx.apply(&ws, &ws.revision().unwrap(), || Ok(())).unwrap();
    let manifest = p.0.join("wingapi.yaml");
    let case = p.0.join("cases/editions-ok.yaml");
    assert_eq!(
        p.source(),
        OP.replace("/demo/catalog/editions", "/v2")
    );
    assert_eq!(
        read_text(&manifest).unwrap(),
        MANIFEST.replace("{{baseUrl}}", "{{other}}")
    );
    assert_eq!(
        read_text(&case).unwrap(),
        CASE.replace("equals: 200", "equals: 201")
    );
    let ws = Workspace::open(&p.0).unwrap();
    tx.reverse();
    tx.apply(&ws, &ws.revision().unwrap(), || Ok(())).unwrap();
    assert_eq!(p.source(), OP);
    assert_eq!(read_text(&manifest).unwrap(), MANIFEST);
    assert_eq!(read_text(&case).unwrap(), CASE);
}

#[test]
fn query_edits_keep_neighboring_rows_and_new_numbers_are_scalars() {
    let p = Project::new(OP);
    let mut ws = Workspace::open(&p.0).unwrap();
    let mut item = ws.read_item(KEY).unwrap();
    item.request.query[1].name = "language".into();
    ws.save(&item).unwrap();
    let changed = OP.replace("locale", "language");
    assert_eq!(p.source(), changed);
    item.request.query.remove(1);
    ws.save(&item).unwrap();
    assert_eq!(
        p.source(),
        changed.replace("    - {name: language, type: string}\n", "")
    );
    item.request.query.insert(1, Field::new("lang", "zh"));
    ws.save(&item).unwrap();
    assert!(
        p.source()
            .contains("    - {name: binding, type: string}\n")
    );
    item.id = "another".into();
    item.name = "另一条".into();
    ws.save(&item).unwrap();
    let text = read_text(&p.0.join(ws.item_path("another").unwrap())).unwrap();
    assert!(text.contains("status: 200"), "{text}");
    assert!(!text.contains("$serde_json"));
    assert_eq!(
        Workspace::open(&p.0).unwrap().read_item("another").unwrap(),
        item
    );
}

#[test]
fn omitted_request_only_gets_the_edited_fields() {
    let src = "kind: Operation\nformat: 1\nid: op_library_editions\nservice: library\n";
    let p = Project::new(src);
    let mut ws = Workspace::open(&p.0).unwrap();
    let mut item = ws.read_item(KEY).unwrap();
    item.request.path = "/new".into();
    ws.save(&item).unwrap();
    assert_eq!(p.source(), format!("{src}request:\n  path: /new\n"));
}

#[test]
fn changed_anchor_does_not_silently_change_another_field() {
    let src = OP.replace(
        "name: 版本列表",
        "name: &label 版本列表\ndescription: *label",
    );
    let p = Project::new(&src);
    let mut ws = Workspace::open(&p.0).unwrap();
    let mut item = ws.read_item(KEY).unwrap();
    item.name = "修改名称".into();
    assert!(ws.save(&item).is_err());
    assert_eq!(p.source(), src);
}

#[test]
fn implicit_script_id_is_not_written_when_changing_the_path() {
    let src = format!("{OP}hooks:\n  before:\n    - kind: script\n      value: '1'\n");
    let p = Project::new(&src);
    let mut ws = Workspace::open(&p.0).unwrap();
    let mut item = ws.read_item(KEY).unwrap();
    item.request.path = "/new".into();
    ws.save(&item).unwrap();
    assert_eq!(
        p.source(),
        src.replace("/demo/catalog/editions", "/new")
    );
}
