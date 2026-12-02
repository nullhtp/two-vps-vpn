use crate::{check_status, rpc, Stack};
use anyhow::Result;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};
use vpn_domain::{deployment::Request, Role};
use vpn_platform::ssh::{Prompt, TerminalPrompt};

pub enum Gateway {
    NoSsh(anyhow::Error),
    NoStatus(anyhow::Error),
    Report(Value),
}
pub struct ServerCheck {
    pub role: Role,
    pub at: u64,
    pub gateway: Gateway,
}
impl ServerCheck {
    pub fn verified(&self) -> bool {
        matches!(&self.gateway, Gateway::Report(row) if check_status(row).is_ok())
    }
}
impl Stack {
    pub fn inspect_servers(
        &self,
        report: impl FnMut(&ServerCheck) -> Result<()>,
    ) -> Result<[ServerCheck; 2]> {
        self.inspect_servers_with_prompt(report, &TerminalPrompt)
    }
    pub fn inspect_servers_with_prompt(
        &self,
        mut report: impl FnMut(&ServerCheck) -> Result<()>,
        prompt: &dyn Prompt,
    ) -> Result<[ServerCheck; 2]> {
        let request = Request::Status {
            pair: self.deployment()?.pair,
        };
        let mut inspect = |role| -> Result<ServerCheck> {
            let gateway = match self.connect_with_prompt(role, prompt) {
                Err(err) => Gateway::NoSsh(err),
                Ok(mut ssh) => match rpc(&mut ssh, "rpc", &request) {
                    Ok(row) => Gateway::Report(row),
                    Err(err) => Gateway::NoStatus(err),
                },
            };
            let at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let check = ServerCheck { role, at, gateway };
            report(&check)?;
            Ok(check)
        };
        Ok([inspect(Role::A)?, inspect(Role::B)?])
    }
    pub fn check(&self) -> Result<Vec<Value>> {
        self.inspect_servers(|_| Ok(()))?
            .into_iter()
            .map(|report| match report.gateway {
                Gateway::Report(row) => {
                    check_status(&row)?;
                    Ok(row)
                }
                Gateway::NoStatus(err) | Gateway::NoSsh(err) => Err(err),
            })
            .collect()
    }
}
