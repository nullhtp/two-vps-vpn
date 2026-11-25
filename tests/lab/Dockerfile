FROM ubuntu:24.04
ENV container=docker
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    systemd systemd-sysv openssh-server sudo python3 iproute2 ca-certificates \
    && useradd -m -G sudo vpnsetupuser \
    && printf 'PermitRootLogin yes\nPasswordAuthentication yes\n' > /etc/ssh/sshd_config.d/00-local-test.conf \
    && rm -f /etc/ssh/ssh_host_* /var/lib/dbus/machine-id \
    && truncate -s 0 /etc/machine-id
CMD ["/sbin/init"]
