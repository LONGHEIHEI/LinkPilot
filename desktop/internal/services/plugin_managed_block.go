package services

import (
	"bytes"
	"errors"
	"fmt"
	"strings"
)

// All config.files targets use the same host-owned managed block markers. The
// markers are comments in npmrc, INI (pip) and TOML (uv/cargo), so a block is
// syntactically inert until its owned lines are merged by a format-aware
// parser. The plugin ID in the marker lets multiple plugins own independent
// blocks in the same file.
func validateManagedBlockBody(body string) error {
	for _, line := range strings.Split(body, "\n") {
		trimmed := strings.TrimLeft(strings.TrimRight(line, "\r"), " \t")
		if strings.HasPrefix(trimmed, gitConfigBlockBeginPrefix) || strings.HasPrefix(trimmed, gitConfigBlockEndPrefix) {
			return errors.New("配置块内容不能包含 LinkPilot 托管块标记行")
		}
	}
	return nil
}

// wrapManagedBlock wraps a validated plugin body using the file's line ending
// style. The block always ends with a newline so replacing/removing it never
// needs to rewrite surrounding bytes.
func wrapManagedBlock(id, body, eol string) []byte {
	normalized := strings.ReplaceAll(body, "\r\n", "\n")
	if !strings.HasSuffix(normalized, "\n") {
		normalized += "\n"
	}
	var builder strings.Builder
	builder.WriteString(gitConfigBlockBeginPrefix)
	builder.WriteString(id)
	builder.WriteString(gitConfigBlockBeginSuffix)
	builder.WriteByte('\n')
	builder.WriteString(gitConfigBlockWarning)
	builder.WriteByte('\n')
	builder.WriteString(normalized)
	builder.WriteString(gitConfigBlockEndPrefix)
	builder.WriteString(id)
	builder.WriteString(gitConfigBlockEndSuffix)
	builder.WriteByte('\n')
	out := builder.String()
	if eol != "" && eol != "\n" {
		out = strings.ReplaceAll(out, "\n", eol)
	}
	return []byte(out)
}

// detectConfigEOL picks the newline style for an inserted managed block from
// the existing file without rewriting any existing bytes.
func detectConfigEOL(data []byte) string {
	index := bytes.IndexByte(data, '\n')
	if index > 0 && data[index-1] == '\r' {
		return "\r\n"
	}
	return "\n"
}

// parseManagedBlocks scans data for well-formed managed blocks. Malformed,
// nested, unterminated, orphaned or duplicated markers are rejected so a
// partially damaged block is never silently rewritten.
func parseManagedBlocks(data []byte, label string) ([]gitConfigBlock, error) {
	blocks := make([]gitConfigBlock, 0, 2)
	seen := map[string]struct{}{}
	openID := ""
	openStart := 0
	offset := 0
	for offset < len(data) {
		newline := bytes.IndexByte(data[offset:], '\n')
		lineEnd := len(data)
		next := len(data)
		if newline >= 0 {
			lineEnd = offset + newline
			next = lineEnd + 1
		}
		rawLine := string(data[offset:lineEnd])
		line := strings.TrimSuffix(rawLine, "\r")
		trimmedLeft := strings.TrimLeft(line, " \t")
		isBegin := strings.HasPrefix(trimmedLeft, gitConfigBlockBeginPrefix)
		isEnd := strings.HasPrefix(trimmedLeft, gitConfigBlockEndPrefix)
		if isBegin {
			match := gitConfigBlockBeginPattern.FindStringSubmatch(line)
			if match == nil || !validManagedBlockID(match[1]) {
				return nil, fmt.Errorf("%s 中的 LinkPilot 托管块起始标记无效（在 %d 字节附近）", label, offset)
			}
			if openID != "" {
				return nil, fmt.Errorf("%s 中的 LinkPilot 托管块标记嵌套或重复", label)
			}
			openID = match[1]
			openStart = offset
		} else if isEnd {
			match := gitConfigBlockEndPattern.FindStringSubmatch(line)
			if match == nil || !validManagedBlockID(match[1]) {
				return nil, fmt.Errorf("%s 中的 LinkPilot 托管块结束标记无效（在 %d 字节附近）", label, offset)
			}
			if openID == "" {
				return nil, fmt.Errorf("%s 中的 LinkPilot 托管块缺少起始标记", label)
			}
			if match[1] != openID {
				return nil, fmt.Errorf("%s 中的 LinkPilot 托管块标记不匹配", label)
			}
			if _, duplicate := seen[openID]; duplicate {
				return nil, fmt.Errorf("%s 中插入了 %s 的 LinkPilot 托管块重复", label, openID)
			}
			seen[openID] = struct{}{}
			blocks = append(blocks, gitConfigBlock{id: openID, start: openStart, end: next})
			openID = ""
		}
		offset = next
	}
	if openID != "" {
		return nil, fmt.Errorf("%s 中插入 %s 的 LinkPilot 托管块缺少结束标记", label, openID)
	}
	return blocks, nil
}

func findManagedBlockIn(blocks []gitConfigBlock, id string) (gitConfigBlock, bool) {
	for _, block := range blocks {
		if block.id == id {
			return block, true
		}
	}
	return gitConfigBlock{}, false
}

// removeManagedBlockAt removes the given block span and, when it was appended
// with an inserted separator and is still at EOF, the separator as well.
func removeManagedBlockAt(current []byte, block gitConfigBlock, insertedSeparator bool) []byte {
	start, end := block.start, block.end
	if insertedSeparator && end == len(current) {
		eol := detectConfigEOL(current[block.start:block.end])
		if start >= len(eol) && bytes.Equal(current[start-len(eol):start], []byte(eol)) {
			start -= len(eol)
		}
	}
	result := make([]byte, 0, len(current)-(end-start))
	result = append(result, current[:start]...)
	result = append(result, current[end:]...)
	return result
}
