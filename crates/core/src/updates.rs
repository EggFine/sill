//! Opt-in, side-by-side portable updates. Only fetch this repository's stable
//! x64 package. Never run, extract or replace an executable.
use crate::{files, sys::http};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const RELEASES: &str = "https://github.com/EggFine/sill/releases";
const MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Unpublished,
    Current,
    Available(Release),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    version: String,
    size: usize,
    sha256: String,
}
impl Release {
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn digest(&self) -> &str {
        &self.sha256
    }
    pub fn name(&self) -> String {
        format!("Sill-{}-windows-x64.zip", self.version)
    }
    fn verify(&self, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() == self.size && bytes.starts_with(b"PK\x03\x04"),
            "invalid ZIP size or header"
        );
        ensure!(
            files::hex(&Sha256::digest(bytes)) == self.sha256,
            "SHA-256 mismatch"
        );
        Ok(())
    }
}
#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
    digest: Option<String>,
    browser_download_url: String,
}
fn version(s: &str) -> Result<[u32; 3]> {
    let mut parts = s.split('.');
    let mut v = [0; 3];
    for n in &mut v {
        let part = parts.next().context("invalid version")?;
        *n = part.parse()?;
        ensure!(part == n.to_string(), "invalid version");
    }
    ensure!(parts.next().is_none(), "invalid version");
    Ok(v)
}
fn parse(bytes: &[u8], current: &str) -> Result<Status> {
    let meta: Metadata = serde_json::from_slice(bytes)?;
    ensure!(!meta.draft && !meta.prerelease, "expected stable release");
    let latest = meta
        .tag_name
        .strip_prefix('v')
        .context("invalid release tag")?;
    if version(latest)? <= version(current)? {
        return Ok(Status::Current);
    }
    let name = format!("Sill-{latest}-windows-x64.zip");
    let mut assets = meta.assets.into_iter().filter(|a| a.name == name);
    let asset = assets.next().context("missing portable ZIP")?;
    ensure!(
        assets.next().is_none()
            && asset.browser_download_url == format!("{RELEASES}/download/v{latest}/{name}"),
        "unexpected asset"
    );
    ensure!((4..=MAX_BYTES).contains(&asset.size), "unexpected ZIP size");
    let sha = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .context("missing SHA-256")?;
    ensure!(
        sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "malformed SHA-256"
    );
    Ok(Status::Available(Release {
        version: latest.into(),
        size: asset.size,
        sha256: sha.to_ascii_lowercase(),
    }))
}

pub fn check() -> Result<Status> {
    let (code, body, _) = http::get(
        "api.github.com",
        "/repos/EggFine/sill/releases/latest",
        1024 * 1024,
    )?;
    if code == 404 {
        return Ok(Status::Unpublished);
    }
    ensure!(code == 200, "GitHub HTTP {code}");
    parse(&body, env!("CARGO_PKG_VERSION"))
}
fn asset_host(location: &str) -> Result<(&str, String)> {
    let (host, path) = location
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .context("invalid redirect")?;
    ensure!(
        matches!(
            host,
            "release-assets.githubusercontent.com"
                | "objects.githubusercontent.com"
                | "github-releases.githubusercontent.com"
        ) && !path.is_empty()
            && path.bytes().all(|b| b.is_ascii_graphic() && b != b'\\'),
        "unexpected redirect"
    );
    Ok((host, format!("/{path}")))
}
fn fetch(release: &Release) -> Result<Vec<u8>> {
    let path = format!(
        "/EggFine/sill/releases/download/v{}/{}",
        release.version(),
        release.name()
    );
    let (code, body, location) = http::get("github.com", &path, release.size)?;
    let (code, body) = if let Some(url) = location {
        let (host, path) = asset_host(&url)?;
        let (code, body, _) = http::get(host, &path, release.size)?;
        (code, body)
    } else {
        (code, body)
    };
    ensure!(code == 200, "GitHub HTTP {code}");
    Ok(body)
}
#[cfg(windows)]
fn zone_stream(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    name.into()
}
// WinHTTP returns raw bytes. Preserve the Internet zone on the newly
// created ZIP so Windows can apply its usual checks when it is unpacked.
#[cfg(windows)]
fn expected_mark(release: &Release) -> String {
    let url = format!(
        "{RELEASES}/download/v{}/{}",
        release.version(),
        release.name()
    );
    format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={url}\r\n")
}
#[cfg(windows)]
fn mark_download(path: &Path, release: &Release) -> Result<()> {
    let zone = zone_stream(path);
    let mark = expected_mark(release);
    fs::write(&zone, &mark).context("could not mark download origin")?;
    ensure!(
        fs::read_to_string(zone)? == mark,
        "download origin not saved"
    );
    Ok(())
}

fn stage(
    dir: &Path,
    release: &Release,
    download: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<PathBuf> {
    let dest = dir.join(release.name());
    if dest.try_exists()? {
        let metadata = dest.symlink_metadata()?;
        ensure!(
            metadata.is_file()
                && metadata.len() == release.size as u64
                && files::hash(&dest)? == release.sha256,
            "existing file failed verification, move it aside first"
        );
        #[cfg(windows)]
        {
            let mark = fs::read_to_string(zone_stream(&dest))
                .context("cached archive has no origin mark")?;
            ensure!(
                mark == expected_mark(release),
                "cached archive origin changed"
            );
        }
        return Ok(dest);
    }
    let bytes = download()?;
    release.verify(&bytes)?;
    fs::create_dir_all(dir)?;
    let tmp = dest.with_extension(format!("{}.part", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        #[cfg(windows)]
        mark_download(&tmp, release)?;
        ensure!(
            files::hash(&tmp)? == release.sha256,
            "saved ZIP failed verification"
        );
        // Publishing with a hard link is atomic and fails if someone else
        // has created the destination while the download was in progress.
        fs::hard_link(&tmp, &dest)?;
        Ok(())
    })();
    let _ = fs::remove_file(&tmp);
    result?;
    Ok(dest)
}
pub fn download(release: &Release) -> Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("missing LOCALAPPDATA")?)
        .join("Sill")
        .join("Updates");
    ensure!(dir.is_absolute(), "expected absolute update directory");
    stage(&dir, release, || fetch(release))
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const DATA: &[u8] = b"PK\x03\x04fixture";
    fn sample() -> serde_json::Value {
        json!({"tag_name":"v1.10.0","draft":false,"prerelease":false,"assets":[{
            "name":"Sill-1.10.0-windows-x64.zip","size":DATA.len(),
            "digest":format!("sha256:{}",files::hex(&Sha256::digest(DATA))),
            "browser_download_url":format!("{RELEASES}/download/v1.10.0/Sill-1.10.0-windows-x64.zip")
        }]})
    }
    fn read(value: &serde_json::Value) -> Result<Status> {
        parse(&serde_json::to_vec(value)?, "1.9.0")
    }
    #[test]
    fn releases_are_numeric_stable_and_repository_bound() {
        assert!(matches!(read(&sample()), Ok(Status::Available(_))));
        assert_eq!(
            parse(&serde_json::to_vec(&sample()).unwrap(), "2.0.0").unwrap(),
            Status::Current
        );
        for v in [
            "v2",
            "v1.2.3-rc.1",
            "v1.00.1",
            "v1.2.3/path",
            "1.2.3",
            "v1.2.3.4",
        ] {
            let mut data = sample();
            data["tag_name"] = json!(v);
            assert!(read(&data).is_err());
        }
        for field in ["draft", "prerelease"] {
            let mut data = sample();
            data[field] = json!(true);
            assert!(read(&data).is_err());
        }
        for (key, bad) in [
            ("browser_download_url", json!("https://example.com/x")),
            ("digest", json!(null)),
            ("size", json!(MAX_BYTES + 1)),
            ("name", json!("../x.zip")),
        ] {
            let mut data = sample();
            data["assets"][0][key] = bad;
            assert!(read(&data).is_err());
        }
    }
    #[test]
    fn one_https_redirect_to_github_asset_storage_only() {
        assert!(asset_host("https://release-assets.githubusercontent.com/assets/file?q=1").is_ok());
        for url in [
            "http://objects.githubusercontent.com/file",
            "https://example.com/file",
            "https://objects.githubusercontent.com.evil.test/a",
            "https://release-assets.githubusercontent.com@other.test/b",
        ] {
            assert!(asset_host(url).is_err());
        }
    }
    #[test]
    fn verify_before_writing_reuse_intact_zip_and_never_overwrite() -> Result<()> {
        let Status::Available(r) = read(&sample())? else {
            panic!()
        };
        let dir = std::env::temp_dir().join(format!(
            "sill-update-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut bad = DATA.to_vec();
        bad[5] ^= 1;
        assert!(stage(&dir, &r, || Ok(bad)).is_err());
        assert!(!dir.exists());
        let path = stage(&dir, &r, || Ok(DATA.to_vec()))?;
        #[cfg(windows)]
        {
            let mark = fs::read_to_string(zone_stream(&path))?;
            assert!(mark.lines().any(|s| s == "ZoneId=3"));
            assert!(mark.contains(&format!("HostUrl={RELEASES}/download/v1.10.0/{}", r.name())));
        }
        assert_eq!(stage(&dir, &r, || panic!("already cached"))?, path);
        #[cfg(windows)]
        {
            fs::write(
                zone_stream(&path),
                format!("{}ZoneId=0\r\n", expected_mark(&r)),
            )?;
            assert!(stage(&dir, &r, || panic!("must not redownload")).is_err());
        }
        fs::write(&path, b"other")?;
        assert!(stage(&dir, &r, || panic!("must not replace")).is_err());
        assert_eq!(fs::read(&path)?, b"other");
        fs::remove_file(&path)?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
