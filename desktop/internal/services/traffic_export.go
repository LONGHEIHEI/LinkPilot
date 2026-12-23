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
	trafficExportFormatJSON = "json"
	trafficExportFormatCSV  = "csv"
	trafficExportMaxRecords = 300
)

// ExportTrafficStats writes the provided closed traffic rows as JSON or CSV to
// an explicit path. At most 300 rows are accepted to keep exports bounded; a
// missing extension is filled from the chosen format.
func (s *EngineService) ExportTrafficStats(rows []TrafficClosedConnection, format string, path string) (string, error) {
	format = strings.ToLower(strings.TrimSpace(format))
	if format != trafficExportFormatJSON && format != trafficExportFormatCSV {
		return "", fmt.Errorf("不支持的导出格式：%s", format)
	}
	if len(rows) > trafficExportMaxRecords {
		return "", fmt.Errorf("单次最多导出 %d 条流量记录", trafficExportMaxRecords)
	}
	path = strings.TrimSpace(path)
	if path == "" || strings.ContainsRune(path, 0) || len(path) > 4096 {
		return "", fmt.Errorf("导出路径无效")
	}
	if filepath.Ext(path) == "" {
		path += "." + format
	}
	exported := make([]TrafficClosedConnection, len(rows))
	copy(exported, rows)
	for index := range exported {
		if exported[index].RuleAttribution != nil {
			attribution := *exported[index].RuleAttribution
			exported[index].RuleAttribution = &attribution
		}
	}
	var data []byte
	var err error
	switch format {
	case trafficExportFormatJSON:
		data, err = marshalTrafficStatsJSON(exported)
	case trafficExportFormatCSV:
		data, err = marshalTrafficStatsCSV(exported)
	}
	if err != nil {
		return "", fmt.Errorf("生成流量记录导出失败：%w", err)
	}
	if dir := filepath.Dir(path); dir != "" {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return "", fmt.Errorf("创建导出目录失败：%w", err)
		}
	}
	if err := os.WriteFile(path, data, 0o600); err != nil {
		return "", fmt.Errorf("写入流量记录导出失败：%w", err)
	}
	return path, nil
}

func marshalTrafficStatsJSON(rows []TrafficClosedConnection) ([]byte, error) {
	payload := struct {
		Format     string                    `json:"format"`
		ExportedAt time.Time                 `json:"exported_at"`
		Count      int                       `json:"count"`
		Rows       []TrafficClosedConnection `json:"rows"`
	}{
		Format:     "linkpilot-traffic-stats",
		ExportedAt: time.Now().UTC(),
		Count:      len(rows),
		Rows:       rows,
	}
	if payload.Rows == nil {
		payload.Rows = []TrafficClosedConnection{}
	}
	data, err := json.MarshalIndent(payload, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(data, '\n'), nil
}

func marshalTrafficStatsCSV(rows []TrafficClosedConnection) ([]byte, error) {
	var buffer bytes.Buffer
	writer := csv.NewWriter(&buffer)
	if err := writer.Write([]string{
		"id", "process", "protocol", "client", "target", "domain", "remote_ip",
		"remote_port", "adapter", "outbound", "outbound_detail", "matched_by",
		"matched_rule", "started_at", "ended_at", "duration_ms", "bytes_up",
		"bytes_down", "rule_key", "rule_set_id", "rule_set_name",
	}); err != nil {
		return nil, err
	}
	for _, row := range rows {
		startedAt := row.StartedAt.UTC().Format(time.RFC3339Nano)
		if row.StartedAt.IsZero() {
			startedAt = ""
		}
		endedAt := row.EndedAt.UTC().Format(time.RFC3339Nano)
		if row.EndedAt.IsZero() {
			endedAt = ""
		}
		ruleKey := ""
		ruleSetID := ""
		ruleSetName := ""
		if row.RuleAttribution != nil {
			ruleKey = row.RuleAttribution.RuleKey
			ruleSetID = row.RuleAttribution.RuleSetID
			ruleSetName = row.RuleAttribution.RuleSetName
		}
		record := []string{
			strconv.FormatUint(row.ID, 10),
			row.Process,
			row.Protocol,
			row.Client,
			row.Target,
			row.Domain,
			row.RemoteIP,
			row.RemotePort,
			row.Adapter,
			row.Outbound,
			row.OutboundDetail,
			row.MatchedBy,
			row.MatchedRule,
			startedAt,
			endedAt,
			strconv.FormatInt(row.DurationMS, 10),
			strconv.FormatInt(row.BytesUp, 10),
			strconv.FormatInt(row.BytesDown, 10),
			ruleKey,
			ruleSetID,
			ruleSetName,
		}
		if err := writer.Write(record); err != nil {
			return nil, err
		}
	}
	writer.Flush()
	if err := writer.Error(); err != nil {
		return nil, err
	}
	return buffer.Bytes(), nil
}
