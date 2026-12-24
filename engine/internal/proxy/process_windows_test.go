//go:build windows

package proxy

import (
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestClientProcessResolverReadsWindowsOwnerTables(t *testing.T) {
	executable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	wantName := filepath.Base(executable)
	resolver := newClientProcessResolver(defaultProcessTableSource())
	check := func(t *testing.T, protocol, clientAddress, listenerAddress string) {
		t.Helper()
		got := resolver.lookup(protocol, clientAddress, listenerAddress)
		if got.PID == 0 || got.Name == "" {
			t.Fatalf("%s lookup = %+v, want current process %s", protocol, got, wantName)
		}
		if !strings.EqualFold(got.Name, wantName) {
			t.Fatalf("%s lookup name = %q, want %q", protocol, got.Name, wantName)
		}
	}

	t.Run("ipv4 tcp", func(t *testing.T) {
		listener, err := net.Listen("tcp4", "127.0.0.1:0")
		if err != nil {
			t.Skipf("IPv4 loopback unavailable: %v", err)
		}
		defer listener.Close()
		accepted := make(chan net.Conn, 1)
		go func() {
			conn, acceptErr := listener.Accept()
			if acceptErr == nil {
				accepted <- conn
			}
		}()
		client, err := net.Dial("tcp4", listener.Addr().String())
		if err != nil {
			t.Fatal(err)
		}
		defer client.Close()
		peer := <-accepted
		defer peer.Close()
		check(t, "socks5", peer.RemoteAddr().String(), peer.LocalAddr().String())
	})

	t.Run("ipv6 tcp", func(t *testing.T) {
		listener, err := net.Listen("tcp6", "[::1]:0")
		if err != nil {
			t.Skipf("IPv6 loopback unavailable: %v", err)
		}
		defer listener.Close()
		accepted := make(chan net.Conn, 1)
		go func() {
			conn, acceptErr := listener.Accept()
			if acceptErr == nil {
				accepted <- conn
			}
		}()
		client, err := net.Dial("tcp6", listener.Addr().String())
		if err != nil {
			t.Fatal(err)
		}
		defer client.Close()
		peer := <-accepted
		defer peer.Close()
		check(t, "http", peer.RemoteAddr().String(), peer.LocalAddr().String())
	})

	t.Run("ipv4 udp", func(t *testing.T) {
		socket, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.ParseIP("127.0.0.1"), Port: 0})
		if err != nil {
			t.Skipf("IPv4 UDP loopback unavailable: %v", err)
		}
		defer socket.Close()
		check(t, "socks5_udp", socket.LocalAddr().String(), "")
	})

	t.Run("ipv6 udp", func(t *testing.T) {
		socket, err := net.ListenUDP("udp6", &net.UDPAddr{IP: net.IPv6loopback, Port: 0})
		if err != nil {
			t.Skipf("IPv6 UDP loopback unavailable: %v", err)
		}
		defer socket.Close()
		check(t, "socks5_udp", socket.LocalAddr().String(), "")
	})
}
