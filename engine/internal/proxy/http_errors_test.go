package proxy

import (
	"bufio"
	"fmt"
	"io"
	"net"
	"net/http"
	"strings"
	"testing"
	"time"
)

func TestHTTPFailedDialReportsConnectFailure(t *testing.T) {
	listener, err := net.Listen("tcp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	target := listener.Addr().String()
	_ = listener.Close()

	for _, tc := range []struct {
		name    string
		request string
	}{
		{"forward", fmt.Sprintf("GET http://%s/ HTTP/1.1\r\nHost: %s\r\n\r\n", target, target)},
		{"connect", fmt.Sprintf("CONNECT %s HTTP/1.1\r\nHost: %s\r\n\r\n", target, target)},
	} {
		t.Run(tc.name, func(t *testing.T) {
			server, err := New(Config{Adapters: []Adapter{{Name: "loopback", SourceIP: "127.0.0.1"}}})
			if err != nil {
				t.Fatal(err)
			}
			messages := make(chan string, 1)
			server.SetConnectFailureHandler(func(message string) { messages <- message })
			endpoints, err := server.Start()
			if err != nil {
				t.Fatal(err)
			}
			defer stopServer(t, server)

			client, err := net.DialTimeout("tcp", endpoints.HTTP, time.Second)
			if err != nil {
				t.Fatal(err)
			}
			defer client.Close()
			_ = client.SetDeadline(time.Now().Add(3 * time.Second))
			if _, err := io.WriteString(client, tc.request); err != nil {
				t.Fatal(err)
			}
			response, err := http.ReadResponse(bufio.NewReader(client), nil)
			if err != nil {
				t.Fatal(err)
			}
			_ = response.Body.Close()
			if response.StatusCode != http.StatusBadGateway {
				t.Fatalf("status = %d, want 502", response.StatusCode)
			}
			select {
			case message := <-messages:
				for _, want := range []string{"connect_failed", "http_status=502", `target="` + target + `"`} {
					if !strings.Contains(message, want) {
						t.Fatalf("message %q missing %q", message, want)
					}
				}
			case <-time.After(time.Second):
				t.Fatal("failed dial did not report connect_failed")
			}
		})
	}
}
