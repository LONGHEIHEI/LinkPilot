package services

import (
	"encoding/csv"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func testTrafficRowsForExport() []TrafficClosedConnection {
	return []TrafficClosedConnection{
		{
			ID: 2, Process: "chrome.exe", Protocol: "tcp", Client: "127.0.0.1:50000",
			Target: "example.com:443", Domain: "example.com", RemoteIP: "192.0.2.44",
			RemotePort: "443", Adapter: "Ethernet", Outbound: "proxy",
			OutboundDetail: "Tokyo", MatchedBy: "rule", MatchedRule: "example.com",
			RuleAttribution: &TrafficRuleAttribution{
				MatchedBy: "rule", RuleKey: "rule:1", RuleSetID: "rs-1", RuleSetName: "Work",
				RuleSetEntryKind: "domain_suffix", RuleSetEntryValue: "example.com",
				Outbound: "proxy",
			},
			StartedAt:  time.Date(2026, 12, 22, 1, 2, 3, 500, time.UTC),
			EndedAt:    time.Date(2026, 12, 22, 1, 2, 8, 0, time.UTC),
			DurationMS: 4500, BytesUp: 100, BytesDown: 900,
		},
		{
			ID: 1, Process: "", Protocol: "udp", Outbound: "direct", MatchedBy: "default",
			StartedAt: time.Time{}, EndedAt: time.Time{},
			DurationMS: 10, BytesUp: 5, BytesDown: 15,
		},
	}
}

func TestExportTrafficStatsJSONAndCSV(t *testing.T) {
	service := &EngineService{}
	dir := t.TempDir()

	jsonPath, err := service.ExportTrafficStats(testTrafficRowsForExport(), "json", filepath.Join(dir, "traffic"))
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasSuffix(jsonPath, ".json") {
		t.Fatalf("json path = %q", jsonPath)
	}
	data, err := os.ReadFile(jsonPath)
	if err != nil {
		t.Fatal(err)
	}
	var payload struct {
		Format string                    `json:"format"`
		Count  int                       `json:"count"`
		Rows   []TrafficClosedConnection `json:"rows"`
	}
	if err := json.Unmarshal(data, &payload); err != nil {
		t.Fatal(err)
	}
	if payload.Format != "linkpilot-traffic-stats" || payload.Count != 2 || len(payload.Rows) != 2 ||
		payload.Rows[0].Process != "chrome.exe" || payload.Rows[0].RuleAttribution == nil ||
		payload.Rows[0].RuleAttribution.RuleSetName != "Work" || payload.Rows[1].Outbound != "direct" {
		t.Fatalf("json payload = %+v", payload)
	}

	csvPath, err := service.ExportTrafficStats(testTrafficRowsForExport(), "csv", filepath.Join(dir, "export", "traffic.csv"))
	if err != nil {
		t.Fatal(err)
	}
	data, err = os.ReadFile(csvPath)
	if err != nil {
		t.Fatal(err)
	}
	rows, err := csv.NewReader(strings.NewReader(string(data))).ReadAll()
	if err != nil {
		t.Fatal(err)
	}
	if len(rows) != 3 || rows[0][0] != "id" || rows[1][1] != "chrome.exe" ||
		rows[1][5] != "example.com" || rows[1][14] != "2026-12-22T01:02:08Z" ||
		rows[1][16] != "100" || rows[1][20] != "Work" || rows[2][13] != "" {
		t.Fatalf("csv rows = %#v", rows)
	}
}

func TestExportTrafficStatsValidationAndBound(t *testing.T) {
	service := &EngineService{}
	dir := t.TempDir()
	if _, err := service.ExportTrafficStats(nil, "xml", filepath.Join(dir, "x")); err == nil {
		t.Fatal("unsupported format accepted")
	}
	if _, err := service.ExportTrafficStats(nil, "json", ""); err == nil {
		t.Fatal("empty path accepted")
	}
	if _, err := service.ExportTrafficStats(nil, "json", filepath.Join(dir, "bad\x00name")); err == nil {
		t.Fatal("NUL path accepted")
	}
	many := make([]TrafficClosedConnection, trafficExportMaxRecords+1)
	if _, err := service.ExportTrafficStats(many, "json", filepath.Join(dir, "many")); err == nil {
		t.Fatal("over-limit rows accepted")
	}
	path, err := service.ExportTrafficStats(nil, "json", filepath.Join(dir, "empty"))
	if err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	var payload struct {
		Count int               `json:"count"`
		Rows  []json.RawMessage `json:"rows"`
	}
	if err := json.Unmarshal(data, &payload); err != nil || payload.Count != 0 || payload.Rows == nil {
		t.Fatalf("empty payload = %+v, err=%v, data=%s", payload, err, data)
	}
}
