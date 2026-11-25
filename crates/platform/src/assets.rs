use anyhow::{ensure, Context, Result};
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};
use vpn_domain::{deployment::IMAGE, hosts::hex_id};

pub const ARCHIVE: &str = "VPN-Node-linux-x64.tar.gz";
pub struct Image {
    pub path: PathBuf,
    ids: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    config: String,
    repo_tags: Option<Vec<String>>,
}

impl Image {
    pub fn matches(&self, reply: &[u8]) -> bool {
        self.ids
            .iter()
            .any(|id| id.as_bytes() == reply.trim_ascii())
    }

    /// The archive and checksum travel with the controller or are explicitly supplied by its owner.
    pub fn open(path: Option<&Path>, expected: Option<&str>) -> Result<Self> {
        let exe = std::env::current_exe()?;
        let path = path
            .map(Path::to_owned)
            .unwrap_or_else(|| exe.with_file_name(ARCHIVE));
        let checksum = match expected {
            Some(s) => s.to_owned(),
            None => {
                let mut sidecar = path.as_os_str().to_owned();
                sidecar.push(".sha256");
                fs::read_to_string(&sidecar).context("Place the node image and its .sha256 file next to VPNAccess, or supply --image and --image-sha256")?.split_whitespace().next().context("Empty image checksum")?.to_string()
            }
        };
        ensure!(hex_id(&checksum, 64), "Invalid SHA-256 checksum");
        let mut file =
            File::open(&path).with_context(|| format!("Cannot open {}", path.display()))?;
        ensure!(file.metadata()?.len() <= 512 << 20, "Image is too large");
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        ensure!(
            hex::encode(hash.finalize()) == checksum,
            "Image checksum mismatch"
        );
        let mut tar = tar::Archive::new(GzDecoder::new(File::open(&path)?));
        let mut manifests = None;
        let mut ids = Vec::new();
        for entry in tar.entries()? {
            let entry = entry?;
            let name = entry.path()?.into_owned();
            if name == Path::new("index.json") {
                #[derive(Deserialize)]
                struct Descriptor {
                    digest: String,
                }
                #[derive(Deserialize)]
                struct Index {
                    manifests: Vec<Descriptor>,
                }
                ensure!(entry.size() < 1 << 20, "Invalid OCI index");
                let index: Index = serde_json::from_reader(entry)?;
                // Containerd identifies an image by its manifest, classic Docker by its configuration.
                ids.extend(
                    index
                        .manifests
                        .into_iter()
                        .map(|d| d.digest)
                        .filter(|d| d.strip_prefix("sha256:").is_some_and(|d| hex_id(d, 64))),
                );
            } else if name == Path::new("manifest.json") {
                ensure!(entry.size() < 1 << 20, "Invalid image manifest");
                let mut bytes = Vec::new();
                entry.take(1 << 20).read_to_end(&mut bytes)?;
                manifests = Some(serde_json::from_slice::<Vec<Manifest>>(&bytes)?);
            }
        }
        let records = manifests.context("Missing Docker archive manifest")?;
        ensure!(
            records.len() == 1
                && records[0]
                    .repo_tags
                    .as_deref()
                    .is_some_and(|tags| tags.len() == 1
                        && tags[0]
                            .strip_prefix("docker.io/library/")
                            .unwrap_or(&tags[0])
                            == IMAGE),
            "Unexpected image tag"
        );
        let cfg = &records[0].config;
        let digest = cfg
            .strip_prefix("blobs/sha256/")
            .or_else(|| cfg.strip_suffix(".json"))
            .context("Invalid image ID")?;
        ensure!(hex_id(digest, 64), "Invalid image configuration digest");
        ids.push(format!("sha256:{digest}"));
        Ok(Self { path, ids })
    }
}
