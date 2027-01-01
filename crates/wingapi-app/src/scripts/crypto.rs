//! 脚本只传入数据和算法名，所有密码运算都在当前请求的 Rust 工作进程内完成。
use super::{LIMIT, STANDARD};
use aes::cipher::{
    BlockModeDecrypt, BlockModeEncrypt, KeyInit, KeyIvInit,
    block_padding::{NoPadding, Pkcs7},
};
use base64::{Engine, engine::general_purpose::URL_SAFE};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use ring::rand::{SecureRandom, SystemRandom};
use rquickjs::{Ctx, Function};
use rsa::{
    Pkcs1v15Sign, PrivateKey, PublicKey,
    pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey},
    pkcs8::{DecodePrivateKey, DecodePublicKey},
    sha2::{Sha224, Sha256, Sha384, Sha512},
};
use sha1::Sha1;
use std::{borrow::Cow, cell::RefCell};

pub(super) fn digest(name: &str, bytes: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > LIMIT || key.len() > 256 * 1024 {
        return None;
    }
    let (hash, mac) = name
        .strip_prefix("hmac")
        .map_or((name, false), |h| (h, true));
    macro_rules! calculate {
        ($ty:ty) => {{
            if mac {
                let mut h = <Hmac<$ty> as KeyInit>::new_from_slice(key).ok()?;
                h.update(bytes);
                h.finalize().into_bytes().to_vec()
            } else {
                <$ty>::digest(bytes).to_vec()
            }
        }};
    }
    Some(match hash {
        "md5" => calculate!(Md5),
        "sha1" => calculate!(Sha1),
        "sha224" => calculate!(Sha224),
        "sha256" => calculate!(Sha256),
        "sha384" => calculate!(Sha384),
        "sha512" => calculate!(Sha512),
        _ => return None,
    })
}

// 文本直接按 UTF-8 借用。仅二进制 WordArray 需要在脚本边界转换编码。
fn bytes(value: &str) -> Option<Cow<'_, [u8]>> {
    if value.len() > LIMIT + 1 {
        return None;
    }
    if let Some(text) = value.strip_prefix(':') {
        Some(Cow::Borrowed(text.as_bytes()))
    } else {
        STANDARD.decode(value).ok().map(Cow::Owned)
    }
}

fn aes(
    input: &[u8],
    key: &[u8],
    iv: &[u8],
    mode: &str,
    pad: bool,
    decrypt: bool,
) -> Option<Vec<u8>> {
    if input.len() > LIMIT
        || (!pad || decrypt) && !input.len().is_multiple_of(16)
        || (decrypt && pad && input.is_empty())
    {
        return None;
    }
    macro_rules! transform {
        ($encrypt:expr, $decrypt:expr) => {{
            if decrypt {
                let cipher = $decrypt.ok()?;
                if pad {
                    cipher.decrypt_padded_vec::<Pkcs7>(input).ok()
                } else {
                    cipher.decrypt_padded_vec::<NoPadding>(input).ok()
                }
            } else {
                let cipher = $encrypt.ok()?;
                Some(if pad {
                    cipher.encrypt_padded_vec::<Pkcs7>(input)
                } else {
                    cipher.encrypt_padded_vec::<NoPadding>(input)
                })
            }
        }};
    }
    macro_rules! by_mode {
        ($ty:ty) => {
            match mode {
                "CBC" => transform!(
                    cbc::Encryptor::<$ty>::new_from_slices(key, iv),
                    cbc::Decryptor::<$ty>::new_from_slices(key, iv)
                ),
                "ECB" => transform!(
                    ecb::Encryptor::<$ty>::new_from_slice(key),
                    ecb::Decryptor::<$ty>::new_from_slice(key)
                ),
                _ => None,
            }
        };
    }
    match key.len() {
        16 => by_mode!(aes::Aes128),
        24 => by_mode!(aes::Aes192),
        32 => by_mode!(aes::Aes256),
        _ => None,
    }
}

// CryptoJS 字符串口令沿用 OpenSSL 的 Salted__ 封装。传入 WordArray 则直接使用原始密钥。
fn cipher(
    data: String,
    key: String,
    iv: String,
    mode: String,
    pad: bool,
    decrypt: bool,
) -> Option<String> {
    let input = bytes(&data)?;
    let key_data = bytes(&key)?;
    if key.starts_with(':') {
        let mut salt = [0u8; 8];
        let body = if decrypt {
            let content = input.strip_prefix(b"Salted__")?;
            salt.copy_from_slice(content.get(..8)?);
            &content[8..]
        } else {
            SystemRandom::new().fill(&mut salt).ok()?;
            &input[..]
        };
        let mut material = Vec::with_capacity(48);
        for _ in 0..3 {
            let mut hash = Md5::new();
            if !material.is_empty() {
                hash.update(&material[material.len() - 16..]);
            }
            hash.update(&key_data);
            hash.update(salt);
            material.extend_from_slice(&hash.finalize());
        }
        let result = aes(body, &material[..32], &material[32..], &mode, pad, decrypt)?;
        if decrypt {
            return Some(STANDARD.encode(result));
        }
        return Some(STANDARD.encode([b"Salted__".as_slice(), &salt, &result].concat()));
    }
    Some(STANDARD.encode(aes(&input, &key_data, &bytes(&iv)?, &mode, pad, decrypt)?))
}

fn der(pem: &str) -> Option<Vec<u8>> {
    if pem.len() > 32768 {
        return None;
    }
    let mut content = pem.trim();
    if let Some(s) = content.strip_prefix("-----BEGIN ") {
        let (tag, data) = s.split_once("-----")?;
        if !matches!(
            tag,
            "PUBLIC KEY" | "RSA PUBLIC KEY" | "PRIVATE KEY" | "RSA PRIVATE KEY"
        ) {
            return None;
        }
        content = data.strip_suffix(&format!("-----END {tag}-----"))?;
    }
    STANDARD
        .decode(content.split_whitespace().collect::<String>())
        .ok()
}

fn public(pem: &str) -> Option<PublicKey> {
    let der = der(pem)?;
    PublicKey::from_public_key_der(&der)
        .or_else(|_| PublicKey::from_pkcs1_der(&der))
        .ok()
}

// 同一次请求里封装密钥和签名往往使用同一个私钥。只缓存最后一次解析结果。
#[derive(Default)]
struct Keys(Option<([u8; 32], PrivateKey)>);
impl Keys {
    fn private(&mut self, pem: &str) -> Option<&PrivateKey> {
        if pem.len() > 32768 {
            return None;
        }
        let id: [u8; 32] = Sha256::digest(pem.as_bytes()).into();
        if self.0.as_ref().is_none_or(|(prev, _)| prev != &id) {
            let der = der(pem)?;
            let key = PrivateKey::from_pkcs8_der(&der)
                .or_else(|_| PrivateKey::from_pkcs1_der(&der))
                .ok()?;
            self.0 = Some((id, key));
        }
        self.0.as_ref().map(|(_, key)| key)
    }
    fn apply(&mut self, alg: &str, pem: &str, message: &[u8]) -> Option<Vec<u8>> {
        let key = self.private(pem)?;
        match alg {
            "SHA1withRSA" => key.pkcs1v15_sign::<Sha1>(message),
            "SHA224withRSA" => key.pkcs1v15_sign::<Sha224>(message),
            "SHA256withRSA" => key.pkcs1v15_sign::<Sha256>(message),
            "SHA384withRSA" => key.pkcs1v15_sign::<Sha384>(message),
            "SHA512withRSA" => key.pkcs1v15_sign::<Sha512>(message),
            // 兼容原接口的私钥封装。该值供对端用公钥读取，不具备保密性。
            "encryptWithPrivateKey" => key.sign(Pkcs1v15Sign::new_unprefixed(), message),
            "decrypt" => key.pkcs1v15_decrypt(message),
            _ => return None,
        }
        .ok()
    }
}

fn verify(alg: String, pem: String, data: String, sig: String) -> Option<bool> {
    let key = public(&pem)?;
    let input = bytes(&data)?;
    let signature = STANDARD.decode(sig).ok()?;
    Some(
        match alg.as_str() {
            "SHA1withRSA" => key.pkcs1v15_verify::<Sha1>(&input, &signature),
            "SHA224withRSA" => key.pkcs1v15_verify::<Sha224>(&input, &signature),
            "SHA256withRSA" => key.pkcs1v15_verify::<Sha256>(&input, &signature),
            "SHA384withRSA" => key.pkcs1v15_verify::<Sha384>(&input, &signature),
            "SHA512withRSA" => key.pkcs1v15_verify::<Sha512>(&input, &signature),
            _ => return None,
        }
        .is_ok(),
    )
}

pub(super) fn install(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let globals = ctx.globals();
    let keys = std::rc::Rc::new(RefCell::new(Keys::default()));
    let imported = keys.clone();
    globals.set(
        "_validRsa",
        Function::new(ctx.clone(), move |raw: String, private: bool| {
            if raw.len() > 32768 {
                return false;
            }
            let Ok(data) = STANDARD.decode(&raw) else {
                return false;
            };
            if private {
                let Ok(key) = PrivateKey::from_pkcs8_der(&data) else {
                    return false;
                };
                imported.borrow_mut().0 = Some((Sha256::digest(raw.as_bytes()).into(), key));
                true
            } else {
                PublicKey::from_public_key_der(&data).is_ok()
            }
        })?,
    )?;
    globals.set(
        "_utf8",
        Function::new(ctx.clone(), |data: String, fatal: bool| {
            let input = bytes(&data)?;
            if fatal {
                String::from_utf8(input.into_owned()).ok()
            } else {
                Some(String::from_utf8_lossy(&input).into_owned())
            }
        })?,
    )?;
    globals.set(
        "_verifyHmac",
        Function::new(
            ctx.clone(),
            |alg: String, key: String, input: String, sig: String| {
                let (Some(key), Some(input), Some(sig)) = (bytes(&key), bytes(&input), bytes(&sig))
                else {
                    return false;
                };
                macro_rules! check {
                    ($ty:ty) => {{
                        let Ok(mut h) = <Hmac<$ty> as KeyInit>::new_from_slice(&key) else {
                            return false;
                        };
                        h.update(&input);
                        h.verify_slice(&sig).is_ok()
                    }};
                }
                match alg.as_str() {
                    "SHA1" => check!(Sha1),
                    "SHA256" => check!(Sha256),
                    "SHA384" => check!(Sha384),
                    "SHA512" => check!(Sha512),
                    _ => false,
                }
            },
        )?,
    )?;
    globals.set(
        "_rsa",
        Function::new(
            ctx.clone(),
            move |alg: String, pem: String, data: String| {
                let input = bytes(&data)?;
                let result = if alg == "encrypt" {
                    public(&pem)?.pkcs1v15_encrypt(&input).ok()?
                } else {
                    keys.borrow_mut().apply(&alg, &pem, &input)?
                };
                Some(STANDARD.encode(result))
            },
        )?,
    )?;
    globals.set("_verify", Function::new(ctx.clone(), verify)?)?;
    globals.set(
        "_digest",
        Function::new(ctx.clone(), |name: String, data: String, key: String| {
            Some(STANDARD.encode(digest(&name, &bytes(&data)?, &bytes(&key)?)?))
        })?,
    )?;
    globals.set("_aes", Function::new(ctx.clone(), cipher)?)?;
    globals.set(
        "_aesUrl",
        Function::new(ctx.clone(), |text: String, key: String, iv: String| {
            Some(URL_SAFE.encode(aes(
                text.as_bytes(),
                key.as_bytes(),
                iv.as_bytes(),
                "CBC",
                true,
                false,
            )?))
        })?,
    )?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use rsa::{
        Generate,
        pkcs8::{EncodePrivateKey, EncodePublicKey},
    };

    #[test]
    fn aes_checks_lengths_and_preserves_utf8() {
        let key = b"0123456789abcdef";
        let iv = b"9876543210abcdef";
        let text = "离线验证2".as_bytes();
        let encrypted = aes(text, key, iv, "CBC", true, false).unwrap();
        assert_eq!(URL_SAFE.encode(&encrypted), "_4DBAZQAZphga4eyYpWjUw==");
        assert_eq!(aes(&encrypted, key, iv, "CBC", true, true).unwrap(), text);
        assert!(aes(text, &key[..15], iv, "CBC", true, false).is_none());
        assert!(aes(text, key, &iv[..15], "CBC", true, false).is_none());
        assert!(aes(text, key, iv, "ECB", false, false).is_none());
        assert!(aes(&[], key, iv, "CBC", true, true).is_none());
    }

    #[test]
    fn legacy_rsa_envelope_and_signature_use_original_bytes() {
        let key = PrivateKey::generate();
        let public = key.to_public_key();
        let secret = STANDARD.encode(key.to_pkcs8_der().unwrap().as_bytes());
        let pem = STANDARD.encode(public.to_public_key_der().unwrap().as_bytes());
        let mut keys = Keys::default();
        let data = "测试正文".as_bytes();
        let envelope = keys.apply("encryptWithPrivateKey", &secret, data).unwrap();
        public
            .verify(Pkcs1v15Sign::new_unprefixed(), data, &envelope)
            .unwrap();
        for alg in ["SHA256withRSA", "SHA1withRSA"] {
            let sig = STANDARD.encode(keys.apply(alg, &secret, data).unwrap());
            assert_eq!(
                verify(alg.into(), pem.clone(), ":测试正文".into(), sig.clone()),
                Some(true)
            );
            assert_eq!(
                verify(alg.into(), pem.clone(), ":另一正文".into(), sig),
                Some(false)
            );
        }
        assert!(keys.apply("SHA256withRSA", "invalid", data).is_none());
    }
}
