package server

import (
	"bytes"
	"context"
	"strings"
	"testing"
)

func TestServerDNSConfigureHotUpdatesWhileRunningAndRejectsInvalid(t *testing.T) {
	input := strings.Join([]string{
		`{"protocol":1,"id":"configure-stopped","method":"dns.configure","params":{"policy":"off","legacy_servers":["223.5.5.5"]}}`,
		`{"protocol":1,"id":"start-1","method":"engine.start","params":{"mode":"proxy","socks_port":0,"http_port":0,"dns":{"policy":"off","legacy_servers":["127.0.0.1"],"query_timeout_ms":4000},"adapters":[{"name":"loopback","source_ip":"127.0.0.1"}]}}`,
		`{"protocol":1,"id":"configure-1","method":"dns.configure","params":{"policy":"off","legacy_servers":["223.5.5.5","119.29.29.29"],"cache_ttl_ms":180000,"query_timeout_ms":4000,"strict":true,"egress_adapter":"loopback","domain_rules":[{"domain":"example.com","server":"223.5.5.5","address_family":"prefer_ipv4"}],"rewrites":[{"pattern":"rewrite.example","targets":["192.0.2.44"],"enabled":true}]}}`,
		`{"protocol":1,"id":"configure-invalid","method":"dns.configure","params":{"policy":"custom","legacy_servers":["223.5.5.5"]}}`,
		`{"protocol":1,"id":"configure-unknown-adapter","method":"dns.configure","params":{"policy":"off","legacy_servers":["223.5.5.5"],"egress_adapter":"missing"}}`,
		`{"protocol":1,"id":"dns-status-1","method":"dns.status"}`,
		`{"protocol":1,"id":"stop-1","method":"engine.stop"}`,
		`{"protocol":1,"id":"shutdown-1","method":"host.shutdown"}`,
	}, "\n")
	var output bytes.Buffer
	if err := newTestServer(strings.NewReader(input), &output, Metadata{}).Run(context.Background()); err != nil {
		t.Fatalf("Run() failed: %v", err)
	}
	byID := map[string]map[string]any{}
	for _, message := range decodeMessages(t, output.String()) {
		if id, _ := message["id"].(string); id != "" {
			byID[id] = message
		}
	}
	if message := byID["configure-stopped"]; message == nil {
		t.Fatalf("missing configure-stopped in %s", output.String())
	} else if errorObject, ok := message["error"].(map[string]any); !ok || errorObject["code"] != "invalid_state" {
		t.Fatalf("configure-stopped response = %#v", message)
	}
	configured := byID["configure-1"]
	if configured == nil || configured["error"] != nil {
		t.Fatalf("configure-1 response = %#v", configured)
	}
	result := resultObject(t, configured)
	if result["configured"] != true || result["policy"] != "off" || result["strict"] != true || result["egress_adapter"] != "loopback" {
		t.Fatalf("configure-1 result = %#v", result)
	}
	legacy, ok := result["legacy_servers"].([]any)
	if !ok || len(legacy) != 2 || legacy[0] != "223.5.5.5" || legacy[1] != "119.29.29.29" {
		t.Fatalf("configure-1 legacy servers = %#v", result["legacy_servers"])
	}
	for _, id := range []string{"configure-invalid", "configure-unknown-adapter"} {
		message := byID[id]
		if message == nil {
			t.Fatalf("missing %s response in %s", id, output.String())
		}
		if errorObject, ok := message["error"].(map[string]any); !ok || errorObject["code"] != "dns_failed" {
			t.Fatalf("%s response = %#v", id, message)
		}
	}
	status := resultObject(t, byID["dns-status-1"])
	if status["policy"] != "off" || status["strict"] != true {
		t.Fatalf("dns.status after configure = %#v", status)
	}
	statusLegacy, ok := status["legacy_servers"].([]any)
	if !ok || len(statusLegacy) != 2 || statusLegacy[0] != "223.5.5.5" || statusLegacy[1] != "119.29.29.29" {
		t.Fatalf("dns.status legacy servers after invalid configure = %#v", status["legacy_servers"])
	}
}
