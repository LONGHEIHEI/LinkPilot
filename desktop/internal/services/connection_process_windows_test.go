//go:build windows

package services

import (
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestNetworkPortDecoding(t *testing.T) {
	if got := networkPort(0x50C3); got != 50000 {
		t.Fatalf("networkPort(0x50C3) = %d; want 50000", got)
	}
}

func TestResolveConnectionProcessesSupportsIPv4IPv6TCPAndUDP(t *testing.T) {
	executable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	wantName := filepath.Base(executable)
	check := func(t *testing.T, conns []connectionTelemetry, id uint64) {
		t.Helper()
		resolved := resolveConnectionProcesses(conns)
		got := resolved[id]
		if got == "" {
			t.Fatalf("connection %d process was not resolved: %+v", id, resolved)
		}
		if !strings.EqualFold(filepath.Base(strings.ReplaceAll(got, `\`, `/`)), wantName) {
			t.Fatalf("connection %d process = %q, want %q", id, got, wantName)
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
		check(t, []connectionTelemetry{{
			ID: 1, Protocol: "socks5", Client: client.LocalAddr().String(), Listener: listener.Addr().String(),
		}}, 1)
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
		check(t, []connectionTelemetry{{
			ID: 2, Protocol: "http", Client: client.LocalAddr().String(), Listener: listener.Addr().String(),
		}}, 2)
	})

	t.Run("ipv4 udp", func(t *testing.T) {
		socket, err := net.ListenUDP("udp4", &net.UDPAddr{IP: net.ParseIP("127.0.0.1"), Port: 0})
		if err != nil {
			t.Skipf("IPv4 UDP loopback unavailable: %v", err)
		}
		defer socket.Close()
		check(t, []connectionTelemetry{{
			ID: 3, Protocol: "socks5_udp", Client: socket.LocalAddr().String(),
		}}, 3)
	})

	t.Run("ipv6 udp", func(t *testing.T) {
		socket, err := net.ListenUDP("udp6", &net.UDPAddr{IP: net.IPv6loopback, Port: 0})
		if err != nil {
			t.Skipf("IPv6 UDP loopback unavailable: %v", err)
		}
		defer socket.Close()
		check(t, []connectionTelemetry{{
			ID: 4, Protocol: "socks5_udp", Client: socket.LocalAddr().String(),
		}}, 4)
	})
}
