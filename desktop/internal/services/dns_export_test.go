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

func testDNSRecordsForExport() []DNSRecord {
	return []DNSRecord{
		{
			ID: 2, Timestamp: time.Date(2026, 12, 22, 1, 2, 3, 500, time.UTC),
			Domain: "example.com", RecordType: "A", Address: "192.0.2.44",
			Addresses: []string{"192.0.2.44", "192.0.2.45"}, Adapter: "Ethernet",
			Policy: "auto", Transport: "doh", Provider: "AliDNS DoH",
			Server: "dns.alidns.com@223.5.5.5:443", DoHPath: "/dns-query",
			Cached: true, DurationMS: 12.5, Success: true,
		},
		{
			ID: 1, Timestamp: time.Date(2026, 12, 22, 1, 2, 0, 0, time.UTC),
			Domain: "fail.example", RecordType: "AAAA", Adapter: "Ethernet",
			Policy: "auto", Transport: "doh", Provider: "AliDNS DoH",
			Success: false, Error: "timeout",
		},
	}
}

func TestExportDNSRecordsJSONAndCSV(t *testing.T) {
	service := &EngineService{}
	dir := t.TempDir()

	jsonPath, err := service.ExportDNSRecords(testDNSRecordsForExport(), "json", filepath.Join(dir, "records"))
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
		Format  string      `json:"format"`
		Count   int         `json:"count"`
		Records []DNSRecord `json:"records"`
	}
	if err := json.Unmarshal(data, &payload); err != nil {
		t.Fatal(err)
	}
	if payload.Format != "linkpilot-dns-records" || payload.Count != 2 || len(payload.Records) != 2 ||
		payload.Records[0].Domain != "example.com" || !payload.Records[0].Cached ||
		len(payload.Records[0].Addresses) != 2 || payload.Records[1].Error != "timeout" {
		t.Fatalf("json payload = %+v", payload)
	}

	csvPath, err := service.ExportDNSRecords(testDNSRecordsForExport(), "csv", filepath.Join(dir, "export", "records.csv"))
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
	if len(rows) != 3 || rows[0][0] != "timestamp" || rows[1][1] != "example.com" ||
		rows[1][4] != "192.0.2.44;192.0.2.45" || rows[1][11] != "true" || rows[1][13] != "true" ||
		rows[2][14] != "timeout" {
		t.Fatalf("csv rows = %#v", rows)
	}
}

func TestExportDNSRecordsValidationAndBound(t *testing.T) {
	service := &EngineService{}
	dir := t.TempDir()
	if _, err := service.ExportDNSRecords(nil, "xml", filepath.Join(dir, "x")); err == nil {
		t.Fatal("unsupported format accepted")
	}
	if _, err := service.ExportDNSRecords(nil, "json", ""); err == nil {
		t.Fatal("empty path accepted")
	}
	if _, err := service.ExportDNSRecords(nil, "json", filepath.Join(dir, "bad\x00name")); err == nil {
		t.Fatal("NUL path accepted")
	}
	many := make([]DNSRecord, dnsExportMaxRecords+1)
	if _, err := service.ExportDNSRecords(many, "json", filepath.Join(dir, "many")); err == nil {
		t.Fatal("over-limit records accepted")
	}
	// Empty exports still produce a valid bounded document.
	path, err := service.ExportDNSRecords(nil, "json", filepath.Join(dir, "empty"))
	if err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	var payload struct {
		Count   int               `json:"count"`
		Records []json.RawMessage `json:"records"`
	}
	if err := json.Unmarshal(data, &payload); err != nil || payload.Count != 0 || payload.Records == nil {
		t.Fatalf("empty payload = %+v, err=%v, data=%s", payload, err, data)
	}
}
