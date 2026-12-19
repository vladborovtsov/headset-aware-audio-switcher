//! HTTPS transport for the updater, on `ureq` with the Windows certificate store (SChannel).

use crate::update::{self, Http, VERSION};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> Result<Self, String> {
        let tls = native_tls::TlsConnector::new().map_err(|e| format!("cannot set up TLS: {e}"))?;
        let agent = ureq::AgentBuilder::new()
            .tls_connector(Arc::new(tls))
            .timeout(Duration::from_secs(30))
            .https_only(true)
            .build();
        Ok(Self { agent })
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        // Only a generic client name and the program version are sent, nothing about the user.
        let response = self
            .agent
            .get(url)
            .set("User-Agent", &format!("headset-aware-audio-switcher/{VERSION}"))
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(code, resp) => update::describe_http_error(
                    code,
                    resp.header("x-ratelimit-remaining"),
                    resp.header("x-ratelimit-reset"),
                    update::now_secs(),
                ),
                other => format!("request failed: {other}"),
            })?;
        let mut body = Vec::new();
        response
            .into_reader()
            .take(max_bytes as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| format!("download failed: {e}"))?;
        if body.len() > max_bytes {
            return Err(format!("download is larger than the {max_bytes}-byte limit"));
        }
        Ok(body)
    }
}
