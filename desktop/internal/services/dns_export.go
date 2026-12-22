package services

import (
	"bytes"
	"encoding/csv"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

const (
	dnsExportFormatJSON = "json"
	dnsExportFormatCSV  = "csv"
	dnsExportMaxRecords = 300
)

// ExportDNSRecords writes the provided resolver history records as JSON or CSV
// to an explicit path. At most 300 records are accepted to keep exports
// bounded; a missing extension is filled from the chosen format.
func (s *EngineService) ExportDNSRecords(records []DNSRecord, format string, path string) (string, error) {
	format = strings.ToLower(strings.TrimSpace(format))
	if format != dnsExportFormatJSON && format != dnsExportFormatCSV {
		return "", fmt.Errorf("不支持的导出格式：%s", format)
	}
	if len(records) > dnsExportMaxRecords {
		return "", fmt.Errorf("单次最多导出 %d 条 DNS 记录", dnsExportMaxRecords)
	}
	path = strings.TrimSpace(path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return "", fmt.Errorf("导出路径无效")
	}
	if filepath.Ext(path) == "" {
		path += "." + format
	}
	exported := make([]DNSRecord, len(records))
	copy(exported, records)
	for index := range exported {
		exported[index].Addresses = append([]string(nil), exported[index].Addresses...)
		exported[index].RewriteTargets = append([]string(nil), exported[index].RewriteTargets...)
	}
	var data []byte
	var err error
	switch format {
	case dnsExportFormatJSON:
		data, err = marshalDNSRecordsJSON(exported)
	case dnsExportFormatCSV:
		data, err = marshalDNSRecordsCSV(exported)
	}
	if err != nil {
		return "", fmt.Errorf("生成 DNS 记录导出失败：%w", err)
	}
	if dir := filepath.Dir(path); dir != "" {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return "", fmt.Errorf("创建导出目录失败：%w", err)
		}
	}
	if err := os.WriteFile(path, data, 0o600); err != nil {
		return "", fmt.Errorf("写入 DNS 记录导出失败：%w", err)
	}
	return path, nil
}

func marshalDNSRecordsJSON(records []DNSRecord) ([]byte, error) {
	payload := struct {
		Format     string      `json:"format"`
		ExportedAt time.Time   `json:"exported_at"`
		Count      int         `json:"count"`
		Records    []DNSRecord `json:"records"`
	}{
		Format:     "linkpilot-dns-records",
		ExportedAt: time.Now().UTC(),
		Count:      len(records),
		Records:    records,
	}
	if payload.Records == nil {
		payload.Records = []DNSRecord{}
	}
	data, err := json.MarshalIndent(payload, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(data, '\n'), nil
}

func marshalDNSRecordsCSV(records []DNSRecord) ([]byte, error) {
	var buffer bytes.Buffer
	writer := csv.NewWriter(&buffer)
	if err := writer.Write([]string{
		"timestamp", "domain", "record_type", "address", "addresses", "adapter",
		"policy", "transport", "provider", "server", "doh_path", "cached",
		"duration_ms", "success", "error", "rewrite_rule", "rewrite_mode",
		"rewrite_targets",
	}); err != nil {
		return nil, err
	}
	for _, record := range records {
		timestamp := record.Timestamp.UTC().Format(time.RFC3339Nano)
		if record.Timestamp.IsZero() {
			timestamp = ""
		}
		row := []string{
			timestamp,
			record.Domain,
			record.RecordType,
			record.Address,
			strings.Join(record.Addresses, ";"),
			record.Adapter,
			record.Policy,
			record.Transport,
			record.Provider,
			record.Server,
			record.DoHPath,
			strconv.FormatBool(record.Cached),
			strconv.FormatFloat(record.DurationMS, 'f', -1, 64),
			strconv.FormatBool(record.Success),
			record.Error,
			record.RewriteRule,
			record.RewriteMode,
			strings.Join(record.RewriteTargets, ";"),
		}
		if err := writer.Write(row); err != nil {
			return nil, err
		}
	}
	writer.Flush()
	if err := writer.Error(); err != nil {
		return nil, err
	}
	return buffer.Bytes(), nil
}
