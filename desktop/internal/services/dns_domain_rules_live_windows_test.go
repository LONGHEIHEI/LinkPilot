//go:build windows

package services

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"golang.org/x/net/dns/dnsmessage"
	"golang.org/x/net/proxy"
)

type domainRuleMockDNS struct {
	addr string
	ip   [4]byte

	mu      sync.Mutex
	queries map[string]int
}

func startDomainRuleMockDNS(t *testing.T, ip [4]byte) *domainRuleMockDNS {
	t.Helper()
	packet, err := net.ListenPacket("udp4", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	server := &domainRuleMockDNS{
		addr: packet.LocalAddr().String(), ip: ip, queries: map[string]int{},
	}
	t.Cleanup(func() { _ = packet.Close() })
	go func() {
		buf := make([]byte, 4096)
		for {
			n, remote, err := packet.ReadFrom(buf)
			if err != nil {
				return
			}
			var query dnsmessage.Message
			if query.Unpack(buf[:n]) != nil || len(query.Questions) == 0 {
				continue
			}
			server.mu.Lock()
			for _, question := range query.Questions {
				name := strings.TrimSuffix(strings.ToLower(question.Name.String()), ".")
				server.queries[name]++
			}
			server.mu.Unlock()
			answer := dnsmessage.Message{
				Header:    dnsmessage.Header{ID: query.ID, Response: true, RecursionAvailable: true},
				Questions: query.Questions,
			}
			for _, question := range query.Questions {
				if question.Type == dnsmessage.TypeA {
					answer.Answers = append(answer.Answers, dnsmessage.Resource{
						Header: dnsmessage.ResourceHeader{Name: question.Name, Type: dnsmessage.TypeA, Class: dnsmessage.ClassINET, TTL: 30},
						Body:   &dnsmessage.AResource{A: server.ip},
					})
				}
			}
			wire, packErr := answer.Pack()
			if packErr == nil {
				_, _ = packet.WriteTo(wire, remote)
			}
		}
	}()
	return server
}

func (s *domainRuleMockDNS) count(domain string) int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.queries[strings.ToLower(domain)]
}

func (s *domainRuleMockDNS) total() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	total := 0
	for _, count := range s.queries {
		total += count
	}
	return total
}

func queryDomainRuleDNS(t *testing.T, addr, domain string) dnsmessage.Message {
	t.Helper()
	conn, err := net.Dial("udp4", addr)
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	_ = conn.SetDeadline(time.Now().Add(5 * time.Second))
	query := dnsmessage.Message{
		Header: dnsmessage.Header{ID: 42, RecursionDesired: true},
		Questions: []dnsmessage.Question{{
			Name: dnsmessage.MustNewName(domain + "."), Type: dnsmessage.TypeA, Class: dnsmessage.ClassINET,
		}},
	}
	wire, err := query.Pack()
	if err != nil {
		t.Fatal(err)
	}
	if _, err := conn.Write(wire); err != nil {
		t.Fatal(err)
	}
	buf := make([]byte, 4096)
	n, err := conn.Read(buf)
	if err != nil {
		t.Fatal(err)
	}
	var answer dnsmessage.Message
	if err := answer.Unpack(buf[:n]); err != nil {
		t.Fatal(err)
	}
	return answer
}

func answerA(t *testing.T, answer dnsmessage.Message) [4]byte {
	t.Helper()
	if answer.RCode != dnsmessage.RCodeSuccess {
		t.Fatalf("DNS answer rcode = %v: %+v", answer.RCode, answer)
	}
	for _, resource := range answer.Answers {
		if record, ok := resource.Body.(*dnsmessage.AResource); ok {
			return record.A
		}
	}
	t.Fatalf("DNS answer has no A record: %+v", answer)
	return [4]byte{}
}

func domainRuleHTTPViaSOCKS(t *testing.T, socksAddr, domain string, port int) {
	t.Helper()
	dialer, err := proxy.SOCKS5("tcp", socksAddr, nil, &net.Dialer{Timeout: 5 * time.Second})
	if err != nil {
		t.Fatal(err)
	}
	client := &http.Client{
		Timeout: 5 * time.Second,
		Transport: &http.Transport{DialContext: func(ctx context.Context, network, address string) (net.Conn, error) {
			return dialer.(proxy.ContextDialer).DialContext(ctx, network, address)
		}},
	}
	defer client.CloseIdleConnections()
	response, err := client.Get(fmt.Sprintf("http://%s:%d/", domain, port))
	if err != nil {
		t.Fatal(err)
	}
	body, err := io.ReadAll(response.Body)
	response.Body.Close()
	if err != nil {
		t.Fatal(err)
	}
	if string(body) != "domain dns works" {
		t.Fatalf("HTTP via domain resolve returned %q", body)
	}
}

// Exercise domain-specific DNS behavior with the bundled sing-box on loopback
// mocks only: no TUN, routes, adapters, system DNS, or public DNS are touched.
func TestDNSDomainRulesLiveLoopbackBehavior(t *testing.T) {
	executable, err := resolveRuntimeAsset("sing-box.exe")
	if err != nil {
		t.Fatal(err)
	}
	endpoints := map[string]string{
		"nic_ethernet": "127.0.0.1:19911",
		"nic_wifi":     "127.0.0.1:19912",
		"aggregation":  "127.0.0.1:19913",
		"direct":       "127.0.0.1:19914",
	}
	clashAPI := clashAPIConfig{Endpoint: "127.0.0.1:19998", Secret: "test-domain-dns-live"}
	for _, tc := range []struct {
		name    string
		mode    string
		usePool bool
	}{
		{name: "redir-host-single", mode: DNSModeRedirHost},
		{name: "redir-host-pool", mode: DNSModeRedirHost, usePool: true},
		{name: "fakeip-single", mode: DNSModeFakeIP},
		{name: "fakeip-pool", mode: DNSModeFakeIP, usePool: true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
			fakeIP := tc.mode == DNSModeFakeIP
			defaultAnswer := [4]byte{127, 0, 0, 1}
			designatedAnswer := [4]byte{127, 0, 0, 1}
			if !fakeIP {
				defaultAnswer = [4]byte{203, 0, 113, 10}
				designatedAnswer = [4]byte{203, 0, 113, 20}
			}
			defaultDNS := startDomainRuleMockDNS(t, defaultAnswer)
			designatedDNS := startDomainRuleMockDNS(t, designatedAnswer)
			result := dnsResolveResult{Transport: "udp", Server: defaultDNS.addr}
			var pool []dnsResolveResult
			if tc.usePool {
				pool = []dnsResolveResult{{Transport: "udp", Server: defaultDNS.addr}}
			}
			domainRules := []DNSDomainRule{{Domain: "match.example.com", Server: designatedDNS.addr}}
			_, generatedPath, _, err := writeSingBoxConfigWithOptions(
				endpoints, AdapterView{Name: "", Address: "127.0.0.1"}, result,
				nil, compatibilityPlan{}, false,
				tunConfigOptions{
					IPv4Address:    "172.19.0.1/30",
					DNSPolicy:      "auto",
					DNSMode:        tc.mode,
					DNSUpstreams:   pool,
					DNSDomainRules: domainRules,
					ConfigName:     tc.name + ".json",
					ClashAPI:       &clashAPI,
				},
			)
			if err != nil {
				t.Fatal(err)
			}
			generated, err := os.ReadFile(generatedPath)
			if err != nil {
				t.Fatal(err)
			}
			var generatedConfig map[string]any
			if err := json.Unmarshal(generated, &generatedConfig); err != nil {
				t.Fatal(err)
			}
			dnsConfig := generatedConfig["dns"]
			dnsMap, ok := dnsConfig.(map[string]any)
			if !ok {
				t.Fatalf("generated config missing DNS map: %s", generated)
			}
			dnsPort := poolTestPort(t)
			socksPort := poolTestPort(t)
			directory := t.TempDir()
			safeConfig := map[string]any{
				"log": map[string]any{"level": "warn"},
				"dns": dnsMap,
				"inbounds": []any{
					map[string]any{
						"type": "direct", "tag": "test-dns", "listen": "127.0.0.1",
						"listen_port": dnsPort,
					},
					map[string]any{
						"type": "socks", "tag": "test-socks", "listen": "127.0.0.1",
						"listen_port": socksPort,
					},
				},
				"outbounds": []any{map[string]any{"type": "direct", "tag": "test-direct"}},
				"route": map[string]any{
					"default_domain_resolver": dnsMap["final"],
					"rules": []any{
						map[string]any{"inbound": "test-dns", "action": "sniff", "timeout": "50ms"},
						map[string]any{"inbound": "test-dns", "action": "hijack-dns"},
						map[string]any{"action": "resolve", "strategy": "prefer_ipv4"},
					},
				},
			}
			if fakeIP {
				safeConfig["experimental"] = map[string]any{
					"cache_file": map[string]any{
						"enabled": true, "store_fakeip": true,
						"path": filepath.Join(directory, "sing-box.db"),
					},
				}
			}
			path := filepath.Join(directory, "config.json")
			data, err := json.Marshal(safeConfig)
			if err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(path, data, 0o600); err != nil {
				t.Fatal(err)
			}
			checkSingBoxConfig(t, executable, path)
			logs, err := os.Create(filepath.Join(directory, "singbox.log"))
			if err != nil {
				t.Fatal(err)
			}
			command := exec.Command(executable, "run", "--disable-color", "-c", path)
			command.Stdout = logs
			command.Stderr = logs
			if err := command.Start(); err != nil {
				logs.Close()
				t.Fatal(err)
			}
			t.Cleanup(func() {
				_ = command.Process.Kill()
				_ = command.Wait()
				_ = logs.Close()
				if t.Failed() {
					output, _ := os.ReadFile(logs.Name())
					t.Logf("sing-box: %s", output)
				}
			})
			dnsAddr := net.JoinHostPort("127.0.0.1", strconv.Itoa(dnsPort))
			socksAddr := net.JoinHostPort("127.0.0.1", strconv.Itoa(socksPort))
			deadline := time.Now().Add(3 * time.Second)
			for {
				dnsConn, dnsErr := net.DialTimeout("tcp4", dnsAddr, 50*time.Millisecond)
				socksConn, socksErr := net.DialTimeout("tcp4", socksAddr, 50*time.Millisecond)
				if dnsErr == nil {
					dnsConn.Close()
				}
				if socksErr == nil {
					socksConn.Close()
				}
				if dnsErr == nil && socksErr == nil {
					break
				}
				if time.Now().After(deadline) {
					t.Fatal("sing-box did not listen")
				}
				time.Sleep(10 * time.Millisecond)
			}

			matchAnswer := answerA(t, queryDomainRuleDNS(t, dnsAddr, "match.example.com"))
			if fakeIP {
				if matchAnswer[0] != 198 || (matchAnswer[1] != 18 && matchAnswer[1] != 19) {
					t.Fatalf("intercepted DNS did not return FakeIP: %v", matchAnswer)
				}
				if defaultDNS.total() != 0 || designatedDNS.total() != 0 {
					t.Fatalf("intercepted FakeIP DNS queried upstreams: default=%d designated=%d", defaultDNS.total(), designatedDNS.total())
				}
				target := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
					_, _ = w.Write([]byte("domain dns works"))
				}))
				defer target.Close()
				_, portText, _ := net.SplitHostPort(target.Listener.Addr().String())
				port, _ := strconv.Atoi(portText)
				domainRuleHTTPViaSOCKS(t, socksAddr, "match.example.com", port)
				if designatedDNS.count("match.example.com") == 0 {
					t.Fatalf("route resolve did not query designated DNS: designated=%d default=%d", designatedDNS.count("match.example.com"), defaultDNS.count("match.example.com"))
				}
				if defaultDNS.total() != 0 {
					t.Fatalf("route resolve queried default DNS for designated domain: %d", defaultDNS.total())
				}
				designatedBefore := designatedDNS.total()
				domainRuleHTTPViaSOCKS(t, socksAddr, "other.example.com", port)
				if defaultDNS.count("other.example.com") == 0 {
					t.Fatal("route resolve did not query default DNS for unmatched domain")
				}
				if designatedDNS.total() != designatedBefore {
					t.Fatalf("unmatched domain queried designated DNS: before=%d after=%d", designatedBefore, designatedDNS.total())
				}
			} else {
				if matchAnswer != designatedAnswer {
					t.Fatalf("redir-host designated DNS answer = %v, want %v", matchAnswer, designatedAnswer)
				}
				if designatedDNS.count("match.example.com") == 0 || defaultDNS.total() != 0 {
					t.Fatalf("redir-host designated query counts: designated=%d default=%d", designatedDNS.count("match.example.com"), defaultDNS.total())
				}
				otherAnswer := answerA(t, queryDomainRuleDNS(t, dnsAddr, "other.example.com"))
				if otherAnswer != defaultAnswer {
					t.Fatalf("redir-host default DNS answer = %v, want %v", otherAnswer, defaultAnswer)
				}
				if defaultDNS.count("other.example.com") == 0 {
					t.Fatal("redir-host unmatched domain did not use default DNS")
				}
			}
		})
	}
}
