package main

import (
	"net"

	"github.com/amnezia-vpn/amneziawg-go/v3/conn"
	"golang.org/x/sys/unix"
)

// Only the outer socket needs pinning. Both published server endpoints are IPv4.
type macBind struct {
	*conn.StdNetBind
	index int
}

func physicalBind(name string) (conn.Bind, error) {
	uplink, err := net.InterfaceByName(name)
	if err != nil {
		return nil, err
	}
	return &macBind{StdNetBind: conn.NewStdNetBind().(*conn.StdNetBind), index: uplink.Index}, nil
}

func (b *macBind) Open(port uint16) ([]conn.ReceiveFunc, uint16, error) {
	receivers, port, err := b.StdNetBind.Open(port)
	if err != nil {
		return nil, 0, err
	}
	fd, err := b.PeekLookAtSocketFd4()
	if err == nil {
		err = unix.SetsockoptInt(fd, unix.IPPROTO_IP, unix.IP_BOUND_IF, b.index)
	}
	if err != nil {
		b.Close()
		return nil, 0, err
	}
	return receivers, port, nil
}
