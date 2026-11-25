use crate::{
    disk::{self, Disk},
    process,
};
use anyhow::{ensure, Context, Result};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    net::IpAddr,
    path::Path,
};
use time::OffsetDateTime;

#[derive(Serialize, Deserialize)]
pub struct Countries {
    pub month: String,
    pub v4: Vec<(std::net::Ipv4Addr, std::net::Ipv4Addr)>,
    pub v6: Vec<(std::net::Ipv6Addr, std::net::Ipv6Addr)>,
}
fn contains<T: Ord>(ranges: &[(T, T)], ip: T) -> bool {
    let index = ranges.partition_point(|v| v.0 <= ip);
    index > 0 && ip <= ranges[index - 1].1
}
impl Countries {
    pub fn russian(&self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(ip) => contains(&self.v4, ip),
            IpAddr::V6(ip) => contains(&self.v6, ip),
        }
    }
    fn read_month(archive: &Path, month: &str) -> Result<Self> {
        let mut data = Self {
            month: month.into(),
            v4: Vec::new(),
            v6: Vec::new(),
        };
        let mut total4 = 0u64;
        for line in BufReader::new(GzDecoder::new(File::open(archive)?).take(256 << 20)).lines() {
            let line = line?;
            let mut fields = line.split(',');
            let (Some(first), Some(last), Some("RU")) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            match (first.parse::<IpAddr>()?, last.parse::<IpAddr>()?) {
                (IpAddr::V4(a), IpAddr::V4(b)) => {
                    ensure!(
                        a <= b && data.v4.last().is_none_or(|last| last.1 < a),
                        "Invalid country ranges"
                    );
                    total4 += u64::from(u32::from(b) - u32::from(a)) + 1;
                    data.v4.push((a, b));
                }
                (IpAddr::V6(a), IpAddr::V6(b)) => {
                    ensure!(
                        a <= b && data.v6.last().is_none_or(|last| last.1 < a),
                        "Invalid country ranges"
                    );
                    data.v6.push((a, b));
                }
                _ => anyhow::bail!("Invalid country address family"),
            }
        }
        ensure!(
            (1_000_000..120_000_000).contains(&total4)
                && data.v4.len() > 1000
                && data.v6.len() > 100,
            "Incomplete country database"
        );
        Ok(data)
    }
    pub fn rules(&self) -> String {
        fn set<T: std::fmt::Display>(name: &str, ranges: &[(T, T)], out: &mut String) {
            out.push_str(&format!("flush set inet vpn_access {name}\n"));
            for chunk in ranges.chunks(450) {
                let items = chunk
                    .iter()
                    .map(|(a, b)| {
                        let a = a.to_string();
                        let b = b.to_string();
                        if a == b {
                            a
                        } else {
                            format!("{a}-{b}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                out.push_str(&format!(
                    "add element inet vpn_access {name} {{ {items} }}\n"
                ));
            }
        }
        let mut out = String::new();
        set("ru4", &self.v4, &mut out);
        set("ru6", &self.v6, &mut out);
        out
    }
}
pub fn ensure_data(d: &Disk, live: bool) -> Result<Countries> {
    let now = OffsetDateTime::now_utc();
    let year = now.year();
    let month = u8::from(now.month());
    let current = format!("{year}-{month:02}");
    let old = d.maybe::<Countries>("countries.json")?;
    if old.as_ref().is_some_and(|c| c.month == current) {
        return Ok(old.unwrap());
    }
    let prior = if month == 1 {
        format!("{}-12", year - 1)
    } else {
        format!("{year}-{:02}", month - 1)
    };
    for release in [&current, &prior] {
        if old.as_ref().is_some_and(|c| &c.month == release) {
            break;
        }
        let file = tempfile::NamedTempFile::new_in(&d.run)?;
        let path = file.path().to_str().context("Invalid temporary path")?;
        let url = format!("https://download.db-ip.com/free/dbip-country-lite-{release}.csv.gz");
        if process::run(
            "curl",
            &[
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "-fsSL",
                "--retry",
                "1",
                "--max-time",
                "60",
                "--max-filesize",
                "35000000",
                "-o",
                path,
                &url,
            ],
        )
        .is_err()
        {
            continue;
        }
        let data = Countries::read_month(file.path(), release)?;
        if live {
            let rules = data.rules();
            process::output("nft", &["-c", "-f", "-"], Some(rules.as_bytes()))?;
            process::output("nft", &["-f", "-"], Some(rules.as_bytes()))?;
        }
        disk::write(
            &d.root.join("countries.json"),
            &serde_json::to_vec(&data)?,
            0o600,
        )?;
        return Ok(data);
    }
    old.context("Could not download the country database and no verified copy is available")
}
