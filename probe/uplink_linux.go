package main

import (
	"errors"

	"github.com/amnezia-vpn/amneziawg-go/v3/conn"
)

func physicalBind(name string) (conn.Bind, error) {
	return nil, errors.New("выбор физического интерфейса поддерживается на macOS")
}
