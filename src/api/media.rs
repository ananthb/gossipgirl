//! R2 media uploads (`POST /api/media`) and public reads (`GET /media/:key`).

use worker::*;

use crate::auth::Principal;
use crate::helpers::{generate_id, json_error, json_response};

const MAX_MEDIA_BYTES: usize = 5 * 1024 * 1024;

fn allowed_media_ext(content_type: &str) -> Option<&'static str> {
    let base = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        _ => None,
    }
}

fn is_safe_media_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && !key.contains("..")
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub async fn upload(mut req: Request, env: &Env, _principal: &Principal) -> Result<Response> {
    let content_type = req
        .headers()
        .get("Content-Type")
        .ok()
        .flatten()
        .unwrap_or_default();

    let (bytes, mime) = if content_type
        .to_ascii_lowercase()
        .contains("multipart/form-data")
    {
        let form = req.form_data().await?;
        let Some(FormEntry::File(file)) = form.get("file") else {
            return json_error("missing_file", "Expected a multipart 'file' field.", 400);
        };
        let mime = file.type_();
        let bytes = file.bytes().await?;
        (bytes, mime)
    } else {
        let bytes = req.bytes().await?;
        (bytes, content_type)
    };

    if bytes.is_empty() {
        return json_error("empty_file", "Uploaded file is empty.", 400);
    }
    if bytes.len() > MAX_MEDIA_BYTES {
        return json_error("file_too_large", "Maximum upload size is 5 MiB.", 413);
    }
    let Some(ext) = allowed_media_ext(&mime) else {
        return json_error(
            "unsupported_media_type",
            "Only PNG, JPEG, WebP, and GIF images are accepted.",
            415,
        );
    };

    let clean_mime = mime
        .split(';')
        .next()
        .unwrap_or("application/octet-stream")
        .trim()
        .to_ascii_lowercase();
    let key = format!("{}.{ext}", generate_id());
    let bucket = env.bucket("MEDIA")?;
    let metadata = HttpMetadata {
        content_type: Some(clean_mime.clone()),
        cache_control: Some("public, max-age=31536000, immutable".to_string()),
        ..Default::default()
    };
    let size = bytes.len();
    bucket
        .put(&key, bytes)
        .http_metadata(metadata)
        .execute()
        .await?;

    json_response(
        &serde_json::json!({
            "key": key,
            "url": format!("/media/{key}"),
            "contentType": clean_mime,
            "size": size,
        }),
        201,
    )
}

pub async fn serve(env: &Env, key: &str) -> Result<Response> {
    if !is_safe_media_key(key) {
        return json_error("invalid_key", "Invalid media key.", 400);
    }
    let bucket = env.bucket("MEDIA")?;
    let Some(obj) = bucket.get(key).execute().await? else {
        return Response::error("Not Found", 404);
    };
    let Some(body) = obj.body() else {
        return Response::error("Not Found", 404);
    };
    let bytes = body.bytes().await?;
    let content_type = obj
        .http_metadata()
        .content_type
        .unwrap_or_else(|| "application/octet-stream".to_string());

    let headers = Headers::new();
    headers.set("Content-Type", &content_type)?;
    headers.set("X-Content-Type-Options", "nosniff")?;
    headers.set("Cache-Control", "public, max-age=31536000, immutable")?;
    Ok(Response::from_bytes(bytes)?.with_headers(headers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_media_keys_and_mime_types() {
        assert!(is_safe_media_key(
            "550e8400-e29b-41d4-a716-446655440000.png"
        ));
        assert!(!is_safe_media_key("../secret"));
        assert!(!is_safe_media_key("a/b.png"));
        assert!(!is_safe_media_key(""));

        assert_eq!(allowed_media_ext("image/png"), Some("png"));
        assert_eq!(allowed_media_ext("image/jpeg; charset=utf-8"), Some("jpg"));
        assert_eq!(allowed_media_ext("image/svg+xml"), None);
        assert_eq!(allowed_media_ext("text/html"), None);
    }
}
