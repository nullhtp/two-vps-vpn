//! Render Compose as JSON, a strict subset of YAML. Values never pass through a shell.
use crate::{
    deployment::{
        Deployment, AWG_PORT, IMAGE, LINK_PORT, PROJECT, REALITY_TARGET_PORT, RELAY_TCP, RELAY_UDP,
        XRAY_PORT,
    },
    Role,
};
use anyhow::Result;
use serde_json::{json, Value};
use std::net::IpAddr;

fn publish(host: IpAddr, external: u16, internal: u16, proto: &str) -> Value {
    json!({"host_ip":host.to_string(),"published":external.to_string(),"target":internal,"protocol":proto})
}
pub fn project(p: &Deployment, role: Role) -> Result<Value> {
    p.validate()?;
    let node = p.node(role);
    let mut ports = vec![
        publish(node.v4.into(), node.udp, AWG_PORT, "udp"),
        publish(node.v4.into(), node.tcp, XRAY_PORT, "tcp"),
        publish(node.v6.into(), p.transit, LINK_PORT, "udp"),
    ];
    match role {
        Role::A => {
            ports.push(publish(node.v4.into(), p.relay_tcp, RELAY_TCP, "tcp"));
            ports.push(publish(node.v4.into(), p.relay_udp, RELAY_UDP, "udp"));
        }
        Role::B => {
            ports.push(publish(node.v6.into(), node.tcp, XRAY_PORT, "tcp"));
            ports.push(publish(node.v6.into(), node.udp, AWG_PORT, "udp"));
        }
    }
    let service = json!({"image":IMAGE,"pull_policy":"never","init":true,"restart":"unless-stopped","read_only":true,"cap_drop":["ALL"],
        "security_opt":["no-new-privileges:true"],"pids_limit":160,"logging":{"driver":"json-file","options":{"max-size":"8m","max-file":"3"}}});
    let mut gateway = service.clone();
    gateway.as_object_mut().unwrap().extend(json!({"command":["serve"],"cap_add":["NET_ADMIN"],"devices":["/dev/net/tun:/dev/net/tun:rw"],
        "sysctls":{"net.ipv4.ip_forward":"1","net.ipv6.conf.all.forwarding":"1","net.ipv4.conf.all.rp_filter":"0","net.ipv4.conf.default.rp_filter":"0"},
        "tmpfs":["/run:rw,nosuid,nodev,noexec,mode=0755","/tmp:rw,nosuid,nodev,noexec,mode=1777"],
        "volumes":["state:/var/lib/vpn-access","xray-config:/etc/vpn-xray"],
        "networks":["uplink"],"ports":ports,"healthcheck":{"test":["CMD","vpn-node","health"],"interval":"10s","timeout":"5s","retries":6,"start_period":"3m"}}).as_object().unwrap().clone());
    let mut xray = service.clone();
    xray.as_object_mut().unwrap().extend(json!({"entrypoint":["xray"],"command":["run","-config","/etc/vpn-xray/config.json"],
        "user":"65532:0","network_mode":"service:gateway","depends_on":{"gateway":{"condition":"service_healthy","restart":true}},
        "volumes":["xray-config:/etc/vpn-xray:ro"],"tmpfs":["/tmp:rw,nosuid,nodev,noexec,mode=1777"]}).as_object().unwrap().clone());
    let mut services = json!({"gateway":gateway,"xray":xray});
    {
        let mut relay = service;
        relay.as_object_mut().unwrap().extend(json!({"entrypoint":["nginx"],"command":["-c","/etc/vpn-relay.conf","-e","stderr","-g","daemon off;"],
            "user":"65533:65533","network_mode":"service:gateway","depends_on":{"gateway":{"condition":"service_healthy","restart":true}},
            "volumes":["./relay.conf:/etc/vpn-relay.conf:ro"],"tmpfs":["/tmp:rw,nosuid,nodev,noexec,mode=1777"]}).as_object().unwrap().clone());
        services["relay"] = relay;
    }
    let mut network = json!({"driver":"bridge","enable_ipv6":true,"driver_opts":{"com.docker.network.bridge.gateway_mode_ipv4":"nat","com.docker.network.bridge.gateway_mode_ipv6":"nat","com.docker.network.host_ipv4":node.v4,"com.docker.network.host_ipv6":node.v6}});
    if p.dedicated_bridge {
        network["driver_opts"]["com.docker.network.bridge.name"] = json!("br-vpnaccess");
    }
    Ok(
        json!({"name":PROJECT,"services":services,"volumes":{"state":{},"xray-config":{}},
        "networks":{"uplink":network}}),
    )
}
pub fn relay_config(p: &Deployment, role: Role) -> String {
    let mut config = format!(
        r#"load_module /usr/lib/nginx/modules/ngx_stream_module.so;
worker_processes 1;
pid /tmp/nginx.pid;
error_log stderr warn;
events {{ worker_connections 2048; }}
stream {{
  resolver 127.0.0.11 valid=5m;
  proxy_connect_timeout 8s;
  server {{
    listen 127.0.0.1:{REALITY_TARGET_PORT};
    set $tls_target {}:443;
    proxy_pass $tls_target;
  }}
"#,
        p.server_name(role)
    );
    if role == Role::A {
        config.push_str(&format!(
            r#"  server {{ listen 0.0.0.0:{RELAY_TCP}; proxy_timeout 1h; proxy_pass [{}]:{}; }}
  server {{ listen 0.0.0.0:{RELAY_UDP} udp; proxy_timeout 3m; proxy_pass [{}]:{}; }}
"#,
            p.b.v6, p.b.tcp, p.b.v6, p.b.udp
        ));
    }
    config.push_str("}\n");
    config
}
