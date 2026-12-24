package proxy

import (
	"net"
	"testing"
)

func TestClientProcessResolverMatchesTCPAndUDPOwnersAcrossFamilies(t *testing.T) {
	source := processTableSource{
		tcp4: func() []tcpOwnerEndpoint {
			return []tcpOwnerEndpoint{{LocalPort: 50001, RemotePort: 1080, PID: 101}}
		},
		tcp6: func() []tcpOwnerEndpoint {
			return []tcpOwnerEndpoint{
				{LocalPort: 50002, RemotePort: 1080, PID: 102},
				{LocalPort: 50003, RemotePort: 1080, PID: 103},
			}
		},
		udp4: func() []udpOwnerEndpoint {
			return []udpOwnerEndpoint{{LocalPort: 50004, PID: 104}}
		},
		udp6: func() []udpOwnerEndpoint {
			return []udpOwnerEndpoint{{LocalPort: 50005, PID: 105}}
		},
		imageName: func(pid uint32) string {
			switch pid {
			case 101:
				return "chrome.exe"
			case 102:
				return "firefox.exe"
			case 104:
				return "game.exe"
			case 105:
				return "chat.exe"
			}
			return ""
		},
	}
	resolver := newClientProcessResolver(source)

	tests := []struct {
		name     string
		protocol string
		client   string
		listener string
		pid      uint32
		process  string
	}{
		{"ipv4 tcp", "socks5", "127.0.0.1:50001", "127.0.0.1:1080", 101, "chrome.exe"},
		{"ipv6 tcp", "http", "[::1]:50002", "[::1]:1080", 102, "firefox.exe"},
		{"tcp remote port must match listener", "socks5", "127.0.0.1:50001", "127.0.0.1:9999", 0, ""},
		{"ipv4 udp", "socks5_udp", "127.0.0.1:50004", "", 104, "game.exe"},
		{"ipv6 udp", "socks5_udp", "[::1]:50005", "", 105, "chat.exe"},
		{"unknown client", "socks5", "127.0.0.1:59999", "127.0.0.1:1080", 0, ""},
		{"not an endpoint", "socks5", "pipe", "", 0, ""},
	}
	for _, test := range tests {
		got := resolver.lookup(test.protocol, test.client, test.listener)
		if got.PID != test.pid || got.Name != test.process {
			t.Fatalf("%s: lookup = %+v, want pid=%d process=%q", test.name, got, test.pid, test.process)
		}
	}
}

func TestClientProcessResolverRefreshesOwnerTablesOnMiss(t *testing.T) {
	var tcp4 []tcpOwnerEndpoint
	source := processTableSource{
		tcp4: func() []tcpOwnerEndpoint { return tcp4 },
		imageName: func(pid uint32) string {
			if pid == 7 {
				return "new.exe"
			}
			return ""
		},
	}
	resolver := newClientProcessResolver(source)
	if got := resolver.lookup("socks5", "127.0.0.1:51000", "127.0.0.1:1080"); got.PID != 0 {
		t.Fatalf("initial miss lookup = %+v, want empty", got)
	}
	tcp4 = []tcpOwnerEndpoint{{LocalPort: 51000, RemotePort: 1080, PID: 7}}
	got := resolver.lookup("socks5", "127.0.0.1:51000", "127.0.0.1:1080")
	if got.PID != 7 || got.Name != "new.exe" {
		t.Fatalf("lookup after table update = %+v, want pid 7 new.exe", got)
	}
}

func TestRegistryCapturesAndExportsClientProcess(t *testing.T) {
	registry := newRegistry(nil)
	// Begin derives listener and client endpoints from the accepted conn.
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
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
	registry.lookupProcess = func(protocol, clientAddress, listenerAddress string) clientProcessIdentity {
		if protocol == "socks5" && listenerAddress == listener.Addr().String() {
			return clientProcessIdentity{PID: 33, Name: "browser.exe"}
		}
		if protocol == "socks5_udp" && listenerAddress == "" {
			return clientProcessIdentity{PID: 22, Name: "udp.exe"}
		}
		return clientProcessIdentity{}
	}
	tcpSession := registry.Begin("socks5", "", peer)
	udpSession := registry.BeginAddress("socks5_udp", "", "127.0.0.1:50002", peer)

	snapshot := registry.SnapshotWithOptions(SnapshotOptions{IncludeConnections: true})
	byID := make(map[uint64]ConnectionSnapshot, len(snapshot.Connections))
	for _, item := range snapshot.Connections {
		byID[item.ID] = item
	}
	if got := byID[tcpSession.id]; got.PID != 33 || got.Process != "browser.exe" {
		t.Fatalf("active tcp connection identity = %+v", got)
	}
	if got := byID[udpSession.id]; got.PID != 22 || got.Process != "udp.exe" {
		t.Fatalf("active udp connection identity = %+v", got)
	}

	registry.Finish(tcpSession)
	registry.Finish(udpSession)
	closed := registry.SnapshotWithOptions(SnapshotOptions{IncludeClosedConnections: true}).ClosedConnections
	if len(closed) != 2 {
		t.Fatalf("closed connections = %+v", closed)
	}
	closedByID := make(map[uint64]ClosedConnectionSnapshot, len(closed))
	for _, item := range closed {
		closedByID[item.ID] = item
	}
	if got := closedByID[tcpSession.id]; got.PID != 33 || got.Process != "browser.exe" {
		t.Fatalf("closed tcp connection identity = %+v", got)
	}
	if got := closedByID[udpSession.id]; got.PID != 22 || got.Process != "udp.exe" {
		t.Fatalf("closed udp connection identity = %+v", got)
	}
}
