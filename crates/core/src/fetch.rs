//! Getting files from the internet, checked before they are used.

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // The system's own certificates: some virus scanners add one of theirs
        // and refuse every connection that doesn't accept it.
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .user_agent("LaxyToolbox")
            .build()
            .into()
    })
}

/// A small text file.
pub fn text(url: &str) -> Result<String, String> {
    let mut response = agent().get(url).call().map_err(|e| e.to_string())?;
    response.body_mut().read_to_string().map_err(|e| e.to_string())
}

/// Save `url` as `to`. It is written next to it first and only takes its place
/// once the checksum is right: a dropped connection just ends early, and half
/// a program would fail in ways nobody understands.
pub fn file(
    url: &str,
    sha256: &str,
    to: &Path,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f64),
) -> Result<(), String> {
    let part = to.with_added_extension("part");
    let result = (|| {
        let response = agent().get(url).call().map_err(|e| e.to_string())?;
        let total = response.body().content_length();
        let mut body = response.into_body().into_reader();
        let mut file = File::create(&part).map_err(|e| e.to_string())?;
        let (mut hash, mut got, mut buffer) = (Sha256::new(), 0u64, vec![0; 1 << 16]);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            let n = body.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            hash.update(&buffer[..n]);
            got += n as u64;
            if let Some(total) = total.filter(|t| *t > 0) {
                progress(got as f64 / total as f64);
            }
        }
        let hash: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if !hash.eq_ignore_ascii_case(sha256) {
            return Err("The download did not match its published checksum. Try again.".into());
        }
        file.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&part, to).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}
