//! Signed subscription tokens (HMAC-SHA256) and WebCrypto AES-256-GCM sealing.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use wasm_bindgen::JsCast;
use worker::*;

use crate::helpers::hex_decode;

/// Purpose tag embedded inside signed subscription tokens so an opt-in link
/// cannot be replayed as an unsubscribe or preference-management token.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenPurpose {
    Optin,
    Unsub,
    Manage,
}

/// Decoded payload carried by an HMAC-signed subscription token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedTokenPayload {
    #[serde(rename = "p")]
    pub purpose: TokenPurpose,
    #[serde(rename = "s")]
    pub subscriber_id: String,
    #[serde(rename = "o")]
    pub output_ids: Vec<String>,
    #[serde(rename = "e")]
    pub expires_at: i64,
}

/// Compute raw HMAC-SHA256 bytes.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> Result<[u8; 32]> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(key).map_err(|_| Error::from("Invalid HMAC key"))?;
    mac.update(data);
    let out = mac.finalize().into_bytes();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    Ok(arr)
}

/// Verify Meta webhook `X-Hub-Signature-256: sha256=<hex>` in constant time.
/// Fails closed when `app_secret` is empty or the header is malformed.
#[cfg_attr(not(feature = "whatsapp"), allow(dead_code))]
pub fn verify_meta_signature(app_secret: &str, signature_header: &str, body: &[u8]) -> bool {
    if app_secret.is_empty() {
        return false;
    }
    let Some(hex_sig) = signature_header.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Some(provided) = hex_decode(hex_sig) else {
        return false;
    };
    let Ok(expected) = hmac_sha256(app_secret.as_bytes(), body) else {
        return false;
    };
    provided.len() == expected.len() && provided.as_slice().ct_eq(&expected).unwrap_u8() == 1
}

/// Sign a subscription action token as `<b64url(payload)>.<b64url(hmac)>`.
pub fn sign_token(
    secret: &[u8],
    purpose: TokenPurpose,
    subscriber_id: &str,
    output_ids: &[String],
    expires_at: i64,
) -> Result<String> {
    if secret.is_empty() {
        return Err(Error::from("TOKEN_SIGNING_SECRET is empty"));
    }
    let payload = SignedTokenPayload {
        purpose,
        subscriber_id: subscriber_id.to_string(),
        output_ids: output_ids.to_vec(),
        expires_at,
    };
    let payload_json =
        serde_json::to_vec(&payload).map_err(|e| Error::from(format!("token serialize: {e}")))?;
    let payload_b64 = URL_SAFE_NO_PAD.encode(&payload_json);
    let sig = hmac_sha256(secret, payload_b64.as_bytes())?;
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig);
    Ok(format!("{payload_b64}.{sig_b64}"))
}

/// Verify an HMAC-SHA256 token using constant-time comparison, checking
/// expected purpose and expiration against `now_secs`.
pub fn verify_token(
    secret: &[u8],
    token: &str,
    expected_purpose: TokenPurpose,
    now_secs: i64,
) -> Option<SignedTokenPayload> {
    if secret.is_empty() {
        return None;
    }
    let (payload_b64, sig_b64) = token.split_once('.')?;
    if payload_b64.is_empty() || sig_b64.is_empty() || sig_b64.contains('.') {
        return None;
    }
    let provided_sig = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    let expected_sig = hmac_sha256(secret, payload_b64.as_bytes()).ok()?;
    if provided_sig.len() != expected_sig.len() {
        return None;
    }
    if provided_sig.as_slice().ct_eq(&expected_sig).unwrap_u8() != 1 {
        return None;
    }
    let payload_bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let payload: SignedTokenPayload = serde_json::from_slice(&payload_bytes).ok()?;
    if payload.purpose != expected_purpose {
        return None;
    }
    if payload.expires_at < now_secs {
        return None;
    }
    if payload.subscriber_id.is_empty() {
        return None;
    }
    Some(payload)
}

/// Resolve the HMAC signing secret from env, falling back to a fixed dev key
/// strictly when `DEV_MODE` is enabled.
pub async fn signing_secret(env: &Env) -> Result<Vec<u8>> {
    if let Some(s) = crate::helpers::secret_async(env, "TOKEN_SIGNING_SECRET").await {
        return Ok(s.into_bytes());
    }
    if crate::helpers::is_dev_mode(env) {
        return Ok(b"gossipgirl-dev-only-signing-secret-do-not-use-in-prod".to_vec());
    }
    Err(Error::from("TOKEN_SIGNING_SECRET is not configured"))
}

/// Decode a 32-byte AES-256-GCM key from base64 (standard or URL-safe) or hex.
pub fn decode_aes_key(raw: &str) -> Result<[u8; 32]> {
    let trimmed = raw.trim();
    let bytes = if trimmed.len() == 64 {
        hex_decode(trimmed)
    } else {
        STANDARD
            .decode(trimmed)
            .ok()
            .or_else(|| URL_SAFE_NO_PAD.decode(trimmed).ok())
    }
    .ok_or_else(|| Error::from("ENCRYPTION_KEY must be 32-byte base64 or 64-char hex"))?;
    if bytes.len() != 32 {
        return Err(Error::from(
            "ENCRYPTION_KEY must decode to exactly 32 bytes",
        ));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
}

async fn encryption_key_bytes(env: &Env) -> Result<[u8; 32]> {
    if let Some(raw) = crate::helpers::secret_async(env, "ENCRYPTION_KEY").await {
        return decode_aes_key(&raw);
    }
    if crate::helpers::is_dev_mode(env) {
        return Ok([0x42_u8; 32]);
    }
    Err(Error::from("ENCRYPTION_KEY is not configured"))
}

/// Access WebCrypto `SubtleCrypto` in the Workers runtime.
pub fn subtle_crypto() -> Result<web_sys::SubtleCrypto> {
    let global = js_sys::global();
    let crypto = js_sys::Reflect::get(&global, &"crypto".into())
        .map_err(|_| Error::from("Failed to access global crypto"))?;
    let crypto: web_sys::Crypto = crypto
        .dyn_into()
        .map_err(|_| Error::from("Global crypto is not a Crypto instance"))?;
    Ok(crypto.subtle())
}

async fn import_aes_gcm_key(key_bytes: &[u8; 32], usages: &[&str]) -> Result<web_sys::CryptoKey> {
    let subtle = subtle_crypto()?;
    let alg = js_sys::Object::new();
    js_sys::Reflect::set(&alg, &"name".into(), &"AES-GCM".into())
        .map_err(|_| Error::from("reflect AES-GCM name"))?;
    let usage_arr = js_sys::Array::new();
    for u in usages {
        usage_arr.push(&(*u).into());
    }
    let key_arr = js_sys::Uint8Array::from(key_bytes.as_slice());
    let promise = subtle
        .import_key_with_object("raw", &key_arr, &alg, false, &usage_arr)
        .map_err(|_| Error::from("AES-GCM importKey failed"))?;
    let key = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|_| Error::from("AES-GCM importKey await failed"))?;
    Ok(key.into())
}

fn aes_gcm_params(iv: &[u8]) -> Result<js_sys::Object> {
    let params = js_sys::Object::new();
    js_sys::Reflect::set(&params, &"name".into(), &"AES-GCM".into())
        .map_err(|_| Error::from("reflect AES-GCM name"))?;
    let iv_arr = js_sys::Uint8Array::from(iv);
    js_sys::Reflect::set(&params, &"iv".into(), &iv_arr.into())
        .map_err(|_| Error::from("reflect AES-GCM iv"))?;
    Ok(params)
}

/// Encrypt a secret string using AES-256-GCM via WebCrypto `SubtleCrypto`.
/// Returns `v1:<iv_b64url>:<ciphertext_b64url>`.
pub async fn encrypt_secret(env: &Env, plaintext: &str) -> Result<String> {
    let key_bytes = encryption_key_bytes(env).await?;
    let key = import_aes_gcm_key(&key_bytes, &["encrypt"]).await?;
    let mut iv = [0u8; 12];
    getrandom::fill(&mut iv).map_err(|e| Error::from(format!("getrandom iv: {e}")))?;
    let params = aes_gcm_params(&iv)?;
    let subtle = subtle_crypto()?;
    let pt_arr = js_sys::Uint8Array::from(plaintext.as_bytes());
    let promise = subtle
        .encrypt_with_object_and_buffer_source(&params, &key, &pt_arr)
        .map_err(|_| Error::from("AES-GCM encrypt call failed"))?;
    let ct_buf = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|_| Error::from("AES-GCM encrypt await failed"))?;
    let ct_bytes = js_sys::Uint8Array::new(&ct_buf).to_vec();
    Ok(format!(
        "v1:{}:{}",
        URL_SAFE_NO_PAD.encode(iv),
        URL_SAFE_NO_PAD.encode(ct_bytes)
    ))
}

/// Decrypt a `v1:<iv_b64url>:<ciphertext_b64url>` secret using AES-256-GCM.
pub async fn decrypt_secret(env: &Env, encoded: &str) -> Result<String> {
    let mut parts = encoded.split(':');
    let version = parts.next().unwrap_or("");
    let iv_b64 = parts.next().unwrap_or("");
    let ct_b64 = parts.next().unwrap_or("");
    if version != "v1" || iv_b64.is_empty() || ct_b64.is_empty() || parts.next().is_some() {
        return Err(Error::from("Malformed encrypted secret envelope"));
    }
    let iv = URL_SAFE_NO_PAD
        .decode(iv_b64)
        .map_err(|_| Error::from("Invalid encrypted secret IV"))?;
    let ct = URL_SAFE_NO_PAD
        .decode(ct_b64)
        .map_err(|_| Error::from("Invalid encrypted secret ciphertext"))?;
    let key_bytes = encryption_key_bytes(env).await?;
    let key = import_aes_gcm_key(&key_bytes, &["decrypt"]).await?;
    let params = aes_gcm_params(&iv)?;
    let subtle = subtle_crypto()?;
    let ct_arr = js_sys::Uint8Array::from(ct.as_slice());
    let promise = subtle
        .decrypt_with_object_and_buffer_source(&params, &key, &ct_arr)
        .map_err(|_| Error::from("AES-GCM decrypt call failed"))?;
    let pt_buf = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(|_| Error::from("AES-GCM decrypt failed"))?;
    let pt_bytes = js_sys::Uint8Array::new(&pt_buf).to_vec();
    String::from_utf8(pt_bytes).map_err(|_| Error::from("Decrypted secret is not valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_roundtrip_succeeds_for_matching_purpose_and_unexpired() {
        let secret = b"test-signing-secret-123456";
        let outputs = vec!["out-1".to_string(), "out-2".to_string()];
        let token = sign_token(secret, TokenPurpose::Optin, "sub-1", &outputs, 2_000).unwrap();
        let decoded = verify_token(secret, &token, TokenPurpose::Optin, 1_500).unwrap();
        assert_eq!(decoded.subscriber_id, "sub-1");
        assert_eq!(decoded.output_ids, outputs);
        assert_eq!(decoded.purpose, TokenPurpose::Optin);
    }

    #[test]
    fn token_rejects_tampering_wrong_secret_wrong_purpose_and_expiry() {
        let secret = b"test-signing-secret-123456";
        let outputs = vec!["out-1".to_string()];
        let token = sign_token(secret, TokenPurpose::Unsub, "sub-1", &outputs, 2_000).unwrap();

        // Wrong secret
        assert!(verify_token(b"other-secret", &token, TokenPurpose::Unsub, 1_500).is_none());
        // Wrong purpose
        assert!(verify_token(secret, &token, TokenPurpose::Optin, 1_500).is_none());
        assert!(verify_token(secret, &token, TokenPurpose::Manage, 1_500).is_none());
        // Expired
        assert!(verify_token(secret, &token, TokenPurpose::Unsub, 2_001).is_none());
        // Tampered signature byte
        let mut tampered_sig = token.clone();
        let last = tampered_sig.pop().unwrap();
        tampered_sig.push(if last == 'A' { 'B' } else { 'A' });
        assert!(verify_token(secret, &tampered_sig, TokenPurpose::Unsub, 1_500).is_none());
        // Tampered payload
        let (_, sig) = token.split_once('.').unwrap();
        let fake_payload =
            URL_SAFE_NO_PAD.encode(r#"{"p":"unsub","s":"sub-2","o":["out-1"],"e":2000}"#);
        let forged = format!("{fake_payload}.{sig}");
        assert!(verify_token(secret, &forged, TokenPurpose::Unsub, 1_500).is_none());
        // Extra dot or empty parts
        assert!(verify_token(secret, "a.b.c", TokenPurpose::Unsub, 1_500).is_none());
        assert!(verify_token(secret, "", TokenPurpose::Unsub, 1_500).is_none());
    }

    #[test]
    fn decode_aes_key_accepts_base64_and_hex() {
        let bytes = [0xab_u8; 32];
        let b64 = STANDARD.encode(bytes);
        let hex = "ab".repeat(32);
        assert_eq!(decode_aes_key(&b64).unwrap(), bytes);
        assert_eq!(decode_aes_key(&hex).unwrap(), bytes);
        assert!(decode_aes_key("too-short").is_err());
        assert!(decode_aes_key(&"ab".repeat(16)).is_err());
    }
}
