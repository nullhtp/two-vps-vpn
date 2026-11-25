// Command probe checks the real clients without changing the computer's routes.
package main

import (
	"bytes"
	"context"
	"crypto/ecdh"
	"crypto/rand"
	"crypto/tls"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/netip"
	"os"
	"regexp"
	"time"

	"github.com/amnezia-vpn/amneziawg-go/v3/conn"
	"github.com/amnezia-vpn/amneziawg-go/v3/device"
	"github.com/amnezia-vpn/amneziawg-go/v3/tun/netstack"
)

type target struct{ Host, IP, Path, Expect string }
type job struct {
	Addresses, DNS  []netip.Addr
	MTU             int
	UAPI, Interface string
	Targets         []target
}

func generateKey() error {
	b := make([]byte, 32)
	if _, err := rand.Read(b); err != nil {
		return err
	}
	b[0] &= 248
	b[31] &= 127
	b[31] |= 64
	k, err := ecdh.X25519().NewPrivateKey(b)
	if err != nil {
		return err
	}
	return json.NewEncoder(os.Stdout).Encode(map[string]string{
		"private": base64.StdEncoding.EncodeToString(k.Bytes()), "public": base64.StdEncoding.EncodeToString(k.PublicKey().Bytes())})
}

type dialFunc func(context.Context, string, string) (net.Conn, error)

var addressToken = regexp.MustCompile(`[0-9a-fA-F:.]{3,}`)

func containsAddress(body []byte, expected string) bool {
	want, err := netip.ParseAddr(expected)
	if err != nil {
		return false
	}
	for _, token := range addressToken.FindAll(body, -1) {
		got, err := netip.ParseAddr(string(bytes.Trim(token, ".")))
		if err == nil && got == want {
			return true
		}
	}
	return false
}

var errStatus = errors.New("test website returned an HTTP error")
var errExit = errors.New("unexpected exit address")

func check(t target, dial dialFunc) error {
	transport := &http.Transport{DisableKeepAlives: true, DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return dial(ctx, "tcp", net.JoinHostPort(t.IP, "443"))
	}}
	client := &http.Client{Transport: transport, Timeout: 18 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	resp, err := client.Get("https://" + t.Host + t.Path)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 2<<20))
	if err != nil {
		return err
	}
	if resp.StatusCode != 200 {
		return errStatus
	}
	if !containsAddress(body, t.Expect) {
		return errExit
	}
	fmt.Printf("%s → %s (HTTPS %d)\n", t.Host, t.Expect, resp.StatusCode)
	return nil
}
func run() error {
	if len(os.Args) == 2 && os.Args[1] == "keygen" {
		return generateKey()
	}
	var j job
	if err := json.NewDecoder(os.Stdin).Decode(&j); err != nil {
		return err
	}
	tun, stack, err := netstack.CreateNetTUN(j.Addresses, j.DNS, j.MTU)
	if err != nil {
		return err
	}
	bind := conn.NewDefaultBind()
	if j.Interface != "" {
		bind, err = physicalBind(j.Interface)
		if err != nil {
			tun.Close()
			return err
		}
	}
	d := device.NewDevice(tun, bind, device.NewLogger(device.LogLevelSilent, ""))
	defer d.Close()
	if err = d.IpcSet(j.UAPI); err != nil {
		return errors.New("AmneziaWG could not open the profile")
	}
	if err = d.Up(); err != nil {
		return err
	}
	if len(j.Targets) == 0 {
		return errors.New("no internet test sites were specified")
	}
	for _, t := range j.Targets {
		if err := check(t, stack.DialContext); err != nil {
			return err
		}
	}
	return nil
}
func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		var certificate *tls.CertificateVerificationError
		var timed net.Error
		var dns *net.DNSError
		switch {
		case errors.As(err, &certificate):
			os.Exit(20)
		case errors.As(err, &dns):
			os.Exit(24)
		case errors.As(err, &timed) && timed.Timeout():
			os.Exit(21)
		case errors.Is(err, errStatus):
			os.Exit(22)
		case errors.Is(err, errExit):
			os.Exit(23)
		default:
			os.Exit(1)
		}
	}
}
