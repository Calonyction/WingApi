use super::commands::{input, option, variable_store};
use serde_json::{Value, json};
use std::path::Path;
use wingapi_app::{
    api::*,
    protocols::{self, native::Network},
};

pub(super) fn run(root: &Path, mut args: Vec<String>) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "-h" | "--help") {
        return Ok(
            json!({"usage":"wingapi protocol FILE|- [--env NAME] [--var KEY=VALUE]","examples":[
            {"kind":"ws","url":"ws://localhost:9000/echo","messages":["hello"],"receive":1},
            {"kind":"grpc-discover","url":"http://localhost:50051"},
            {"kind":"grpc","url":"http://localhost:50051/demo.Echo/Send","reflect":true,"messages":["name: \"WingApi\""]}]}),
        );
    }
    let mut ctx = Context {
        environment: option(&mut args, "--env")?.unwrap_or_default(),
        ..Default::default()
    };
    while let Some(kv) = option(&mut args, "--var")? {
        let (k, v) = kv.split_once('=').ok_or("变量格式为 key=value")?;
        ctx.runtime.insert(k.into(), v.into());
    }
    let [file] = args.as_slice() else {
        return Err("请提供协议配置文件或 -".into());
    };
    let vars = if root.join("wingapi.yaml").is_file() {
        let ws = Workspace::open(root)?;
        ctx.local = variable_store(&ws)?.load(wingapi_app::storage::load_local)?;
        protocol_variables(&ws.manifest, &ctx)?
    } else {
        if !ctx.environment.is_empty() {
            return Err("未找到环境所属项目".into());
        }
        ctx.runtime
    };
    let plan = protocols::Plan::new(
        &input(file)?,
        Network {
            vars,
            ..Default::default()
        },
        None,
        true,
    )?;
    wingapi_app::http_runtime()?.block_on(plan.execute(Default::default()))
}
