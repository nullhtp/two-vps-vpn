//go:build linux || windows

package main

import (
	"errors"

	"github.com/amnezia-vpn/amneziawg-go/v3/conn"
)

func physicalBind(name string) (conn.Bind, error) {
	return nil, errors.New("selecting a physical interface is supported on macOS")
}
