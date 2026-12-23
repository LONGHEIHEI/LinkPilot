package server

import (
	"strings"
	"testing"

	api "github.com/LONGHEIHEI/LinkPilot/engine/internal/api/v1"
)

func TestParseDNSRecordsQueryDefaultsAndValidation(t *testing.T) {
	query, err := parseDNSRecordsQuery(api.DNSRecordsParams{})
	if err != nil {
		t.Fatal(err)
	}
	if query.Limit != 0 || query.Offset != 0 || query.Query != "" ||
		query.RecordType != "" || query.Outcome != "" {
		t.Fatalf("default query = %+v", query)
	}

	legacy, err := parseDNSRecordsQuery(api.DNSRecordsParams{Max: 40})
	if err != nil || legacy.Limit != 40 {
		t.Fatalf("legacy max query = %+v, %v", legacy, err)
	}
	preferred, err := parseDNSRecordsQuery(api.DNSRecordsParams{Limit: 20, Max: 40})
	if err != nil || preferred.Limit != 20 {
		t.Fatalf("limit precedence query = %+v, %v", preferred, err)
	}
	capped, err := parseDNSRecordsQuery(api.DNSRecordsParams{Limit: 9999})
	if err != nil || capped.Limit != 300 {
		t.Fatalf("capped query = %+v, %v", capped, err)
	}
	normalized, err := parseDNSRecordsQuery(api.DNSRecordsParams{
		Limit:      20,
		Offset:     40,
		Max:        50,
		Query:      "  Example.com  ",
		RecordType: " AAAA ",
		Outcome:    " Cached ",
	})
	if err != nil {
		t.Fatal(err)
	}
	if normalized.Limit != 20 || normalized.Offset != 40 || normalized.Query != "Example.com" ||
		normalized.RecordType != "aaaa" || normalized.Outcome != "cached" {
		t.Fatalf("normalized query = %+v", normalized)
	}

	for _, bad := range []api.DNSRecordsParams{
		{Limit: -1},
		{Max: -1},
		{Offset: -1},
		{RecordType: "mx"},
		{Outcome: "blocked"},
		{Query: "bad\x00term"},
		{Query: strings.Repeat("x", 257)},
	} {
		if _, err := parseDNSRecordsQuery(bad); err == nil {
			t.Fatalf("parseDNSRecordsQuery(%+v) succeeded, want error", bad)
		}
	}
}
