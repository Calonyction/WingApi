//! 浏览器授权只生成一次性链接。用户粘贴完整回调后再校验来源与 state。
use crate::api::{Result, session::secure_url};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};

pub struct Pending {
    client: String,
    redirect: String,
    verifier: String,
    state: String,
}
impl Pending {
    pub fn begin(
        endpoint: &str,
        client: &str,
        redirect: &str,
        scope: &str,
    ) -> Result<(Self, String)> {
        let mut url = secure_url(endpoint)?;
        let callback = secure_url(redirect)?;
        if callback.query().is_some() || client.trim().is_empty() {
            return Err("请填写 Client ID 和不带参数的回调地址".into());
        }
        let random = || -> Result<String> {
            let mut buf = [0u8; 32];
            SystemRandom::new()
                .fill(&mut buf)
                .map_err(|_| "生成随机值失败")?;
            Ok(URL_SAFE_NO_PAD.encode(buf))
        };
        let verifier = random()?;
        let state = random()?;
        let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
        url.query_pairs_mut().extend_pairs([
            ("client_id", client),
            ("response_type", "code"),
            ("redirect_uri", redirect),
            ("scope", scope),
            ("state", &state),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        Ok((
            Self {
                client: client.into(),
                redirect: redirect.into(),
                verifier,
                state,
            },
            url.into(),
        ))
    }
    pub fn finish(&self, client: &str, reply: &str) -> Result<(String, String, String)> {
        let mut url = secure_url(reply)?;
        let mut code = None;
        let mut state = None;
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "code" if code.is_none() => code = Some(v.into_owned()),
                "state" if state.is_none() => state = Some(v.into_owned()),
                "error" | "state" | "code" => return Err("授权被拒绝或回调参数重复".into()),
                _ => {}
            }
        }
        url.set_query(None);
        if client != self.client
            || url != secure_url(&self.redirect)?
            || state.as_ref() != Some(&self.state)
        {
            return Err("请核对回调地址、Client ID 和 state".into());
        }
        Ok((
            code.filter(|c| !c.is_empty()).ok_or("回调缺少授权码")?,
            self.redirect.clone(),
            self.verifier.clone(),
        ))
    }
}
#[test]
fn callback_is_bound_to_request() {
    let (pending, link) = Pending::begin(
        "https://id.test/auth",
        "wingapi",
        "http://localhost:8765/auth",
        "read",
    )
    .unwrap();
    assert!(!link.contains(&pending.verifier));
    assert!(link.contains("code_challenge_method=S256"));
    let url = format!("http://localhost:8765/auth?code=ok&state={}", pending.state);
    assert!(
        pending
            .finish("wingapi", &url.replace("8765", "8766"))
            .is_err()
    );
    assert!(
        pending
            .finish("wingapi", &url.replace(&pending.state, "bad"))
            .is_err()
    );
    assert_eq!(pending.finish("wingapi", &url).unwrap().0, "ok");
}
