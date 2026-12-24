use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{redirect::Policy, Client, Url};
use std::time::Duration;

fn web_url(value: &str) -> Result<Url, ()> {
    let url = Url::parse(value).map_err(|_| ())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(());
    }
    Ok(url)
}

#[tauri::command]
pub async fn fetch_preview_resource(url: String, image: bool) -> Result<(String, String), ()> {
    let mut url = web_url(&url)?;
    // The updater also uses reqwest without a bundled default TLS provider.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(5))
        .user_agent("Fablecraft/1.0 (Link Preview)")
        .build()
        .map_err(|_| ())?;

    for _ in 0..5 {
        let mut response = client.get(url.clone()).send().await.map_err(|_| ())?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get("location")
                .ok_or(())?
                .to_str()
                .map_err(|_| ())?;
            url = web_url(url.join(location).map_err(|_| ())?.as_str())?;
            continue;
        }
        if !response.status().is_success() {
            return Err(());
        }
        let mime = response
            .headers()
            .get("content-type")
            .ok_or(())?
            .to_str()
            .map_err(|_| ())?
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        if image {
            if !matches!(
                mime.as_str(),
                "image/png" | "image/jpeg" | "image/webp" | "image/avif"
            ) {
                return Err(());
            }
        } else if !matches!(mime.as_str(), "text/html" | "application/xhtml+xml") {
            return Err(());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
            bytes.extend_from_slice(&chunk);
            if image {
                if bytes.len() > 2_000_000 {
                    return Err(());
                }
            } else if bytes.len() >= 512 * 1024
                || bytes
                    .windows(7)
                    .rev()
                    .take(chunk.len())
                    .any(|part| part.eq_ignore_ascii_case(b"</head>"))
            {
                break;
            }
        }
        let content = if image {
            format!("data:{mime};base64,{}", STANDARD.encode(bytes))
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        return Ok((url.to_string(), content));
    }
    Err(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn accepts_only_web_destinations_without_credentials() {
        for value in [
            "file:///etc/passwd",
            "https://user:pass@example.org",
            "data:text/html,test",
        ] {
            assert!(super::web_url(value).is_err());
        }
        assert!(super::web_url("https://example.org/path").is_ok());
    }
}
